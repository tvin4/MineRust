use std::collections::BTreeMap;

use parity::dump::read_rows;
use parity::from_base64;
use protocol::{LevelChunkWithLight, LightData, PacketReader};

type AnalError = Box<dyn std::error::Error>;

fn load(path: &str) -> Result<BTreeMap<(i32, i32), LightData>, AnalError> {
    let rows = read_rows(std::path::Path::new(path))?;
    let mut out = BTreeMap::new();
    for row in rows {
        if row.state != "play"
            || row.dir != "clientbound"
            || row.name != "minecraft:level_chunk_with_light"
        {
            continue;
        }
        let bytes = from_base64(&row.b64).ok_or("bad base64 in trace row")?;
        let mut reader = PacketReader::new(&bytes);
        let chunk = LevelChunkWithLight::decode_payload(&mut reader)?;
        out.insert((chunk.chunk_x, chunk.chunk_z), chunk.light);
    }
    Ok(out)
}

fn class(array: &[u8]) -> &'static str {
    if array.iter().all(|b| *b == 0xFF) {
        "all-FF"
    } else if array.iter().all(|b| *b == 0) {
        "all-00"
    } else {
        "mixed"
    }
}

fn dump(label: &str, light: &LightData) {
    println!("-- {label}");
    println!("sky_mask bits: {:?}", bits(&light.sky_mask));
    println!("empty_sky bits: {:?}", bits(&light.empty_sky_mask));
    println!("block_mask bits: {:?}", bits(&light.block_mask));
    println!("empty_block bits: {:?}", bits(&light.empty_block_mask));
    for (i, a) in light.sky_arrays.iter().enumerate() {
        let nibble = a
            .iter()
            .map(|b| ((b & 0xF) as u32) + ((b >> 4) as u32))
            .sum::<u32>();
        println!("sky[{i}] {} len {} nibble-sum {nibble}", class(a), a.len());
    }
    for (i, a) in light.block_arrays.iter().enumerate() {
        let nibble = a
            .iter()
            .map(|b| ((b & 0xF) as u32) + ((b >> 4) as u32))
            .sum::<u32>();
        println!(
            "block[{i}] {} len {} nibble-sum {nibble}",
            class(a),
            a.len()
        );
    }
}

fn bits(mask: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    for (i, b) in mask.iter().enumerate() {
        for bit in 0..8 {
            if (b >> bit) & 1 == 1 {
                out.push(i * 8 + bit);
            }
        }
    }
    out
}

fn main() -> Result<(), AnalError> {
    let mut args = std::env::args().skip(1);
    let vp = args.next().ok_or("usage: light_dump <v> <o> <x> <z>")?;
    let op = args.next().ok_or("usage: light_dump <v> <o> <x> <z>")?;
    let x: i32 = args.next().ok_or("x")?.parse()?;
    let z: i32 = args.next().ok_or("z")?.parse()?;
    let v = load(&vp)?;
    let o = load(&op)?;
    let key = (x, z);
    dump("vanilla", v.get(&key).ok_or("vanilla chunk missing")?);
    dump("ours", o.get(&key).ok_or("ours chunk missing")?);
    Ok(())
}
