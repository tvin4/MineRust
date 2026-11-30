//! Step-28b node comparison: decode the `minecraft:commands` tree of a
//! vanilla trace and of an ours trace, then compare every node this server
//! declares against the vanilla node at the same literal path.
//!
//! The node header (kind, name, parser id, parser properties, executable
//! flag, redirect presence and `suggestions_type`) is compared, not the
//! child **indices** (they depend on the whole tree) and not the `0x20` flag
//! the vanilla 26.3 tree sets on some literals (meaning not established).
//! Children sets are reported separately so a missing branch is visible.
//!
//! ```text
//! cargo run -p parity --example command_tree -- <vanilla.jsonl> <ours.jsonl>
//! ```

use std::collections::BTreeMap;
use std::error::Error;

use parity::dump::read_rows;
use parity::from_base64;

type TreeError = Box<dyn Error>;

/// One decoded command node.
#[derive(Debug, Clone)]
struct Node {
    kind: u8,
    name: Option<String>,
    parser: Option<u32>,
    props: Vec<u8>,
    executable: bool,
    redirect: Option<u32>,
    suggestions: Option<String>,
    children: Vec<u32>,
    /// The node's own encoded bytes (flags..end), for the `--dump` mode.
    raw: Vec<u8>,
}

impl Node {
    /// The header the comparison uses; child indices and flag `0x20` excluded.
    /// A redirect is resolved to its target node's name so two trees that
    /// alias the same literal compare equal even at different indices.
    fn signature(&self, tree: &[Node]) -> String {
        let name = self.name.as_deref().unwrap_or("<none>");
        let props: String = self
            .props
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let redirect = match self.redirect {
            Some(index) => format!(
                "->{}",
                tree.get(index as usize)
                    .and_then(|node| node.name.clone())
                    .unwrap_or_else(|| format!("#{index}"))
            ),
            None => "-".to_owned(),
        };
        format!(
            "kind={} name={name} parser={} props=[{}] exec={} redirect={redirect} suggestions={}",
            self.kind,
            self.parser
                .map(|p| p.to_string())
                .unwrap_or_else(|| "-".to_owned()),
            props,
            self.executable,
            self.suggestions.as_deref().unwrap_or("-"),
        )
    }
}

/// A cursor over a command-tree payload.
struct Cursor<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn byte(&mut self) -> Result<u8, TreeError> {
        let byte = *self.bytes.get(self.pos).ok_or("command tree ended early")?;
        self.pos += 1;
        Ok(byte)
    }

    fn varint(&mut self) -> Result<u32, TreeError> {
        let mut value = 0u32;
        let mut shift = 0;
        loop {
            let byte = self.byte()?;
            value |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            shift += 7;
            if shift > 35 {
                return Err("VarInt too long".into());
            }
        }
    }

    fn skip(&mut self, count: usize) -> Result<(), TreeError> {
        if self.pos + count > self.bytes.len() {
            return Err("command tree property bytes ended early".into());
        }
        self.pos += count;
        Ok(())
    }

    fn string(&mut self) -> Result<String, TreeError> {
        let length = self.varint()? as usize;
        if self.pos + length > self.bytes.len() {
            return Err("command tree string ended early".into());
        }
        let text = String::from_utf8_lossy(&self.bytes[self.pos..self.pos + length]).into_owned();
        self.pos += length;
        Ok(text)
    }
}

/// Decodes a command-tree payload (packet id excluded) into nodes.
fn decode(bytes: &[u8]) -> Result<Vec<Node>, TreeError> {
    let mut cursor = Cursor { bytes, pos: 0 };
    let count = cursor.varint()? as usize;
    let mut nodes = Vec::with_capacity(count);
    for _ in 0..count {
        let node_start = cursor.pos;
        let flags = cursor.byte()?;
        let kind = flags & 0x03;
        let executable = flags & 0x04 != 0;
        let has_redirect = flags & 0x08 != 0;
        let has_suggestions = flags & 0x10 != 0;
        let child_count = cursor.varint()? as usize;
        let mut children = Vec::with_capacity(child_count);
        for _ in 0..child_count {
            children.push(cursor.varint()?);
        }
        let redirect = if has_redirect {
            Some(cursor.varint()?)
        } else {
            None
        };
        let name = if kind == 1 || kind == 2 {
            Some(cursor.string()?)
        } else {
            None
        };
        let mut parser = None;
        let mut props = Vec::new();
        if kind == 2 {
            let id = cursor.varint()?;
            parser = Some(id);
            let start = cursor.pos;
            skip_properties(&mut cursor, id)?;
            props = bytes[start..cursor.pos].to_vec();
        }
        let suggestions = if has_suggestions {
            Some(cursor.string()?)
        } else {
            None
        };
        nodes.push(Node {
            kind,
            name,
            parser,
            props,
            executable,
            redirect,
            suggestions,
            children,
            raw: bytes[node_start..cursor.pos].to_vec(),
        });
    }
    Ok(nodes)
}

/// Skips the parser-specific property bytes (the same table the decoder in
/// `tools` uses; it walks the whole 2333-node vanilla tree exactly).
fn skip_properties(cursor: &mut Cursor<'_>, parser: u32) -> Result<(), TreeError> {
    match parser {
        // `brigadier:` numeric parsers: a flags byte, then each present value.
        1..=4 => {
            let width = if parser == 1 || parser == 3 { 4 } else { 8 };
            let flags = cursor.byte()?;
            if flags & 0x01 != 0 {
                cursor.skip(width)?;
            }
            if flags & 0x02 != 0 {
                cursor.skip(width)?;
            }
        }
        // `brigadier:string`: one VarInt kind.
        5 => {
            cursor.varint()?;
        }
        // `minecraft:entity` and `minecraft:score_holder`: one flags byte.
        6 | 31 => {
            cursor.byte()?;
        }
        // String-id parsers: a length-prefixed string.
        44..=48 => {
            let length = cursor.varint()? as usize;
            cursor.skip(length)?;
        }
        // `minecraft:time`: an i32 minimum.
        43 => cursor.skip(4)?,
        _ => {}
    }
    Ok(())
}

/// Loads the first clientbound `minecraft:commands` payload of a trace.
fn tree_payload(path: &str) -> Result<Vec<u8>, TreeError> {
    for row in read_rows(std::path::Path::new(path))? {
        if row.dir == "clientbound" && row.name == "minecraft:commands" {
            return from_base64(&row.b64).ok_or_else(|| "commands payload is not base64".into());
        }
    }
    Err(format!("{path} has no clientbound minecraft:commands packet").into())
}

/// Builds `path -> node index` for the subtree under a root child.
fn walk(
    nodes: &[Node],
    index: u32,
    prefix: &str,
    out: &mut BTreeMap<String, usize>,
) -> Result<(), TreeError> {
    let node = nodes
        .get(index as usize)
        .ok_or("child index outside the tree")?;
    let name = node
        .name
        .clone()
        .unwrap_or_else(|| format!("<{}:{index}>", node.kind));
    let path = if prefix.is_empty() {
        name
    } else {
        format!("{prefix}/{name}")
    };
    out.insert(path.clone(), index as usize);
    for child in &node.children {
        walk(nodes, *child, &path, out)?;
    }
    Ok(())
}

/// Compares the subtrees of the root children the ours tree declares.
fn compare(vanilla: &[Node], ours: &[Node]) -> Result<(usize, usize, Vec<String>), TreeError> {
    let mut ours_paths: BTreeMap<String, usize> = BTreeMap::new();
    let mut vanilla_paths: BTreeMap<String, usize> = BTreeMap::new();
    for node in &ours[0].children {
        walk(ours, *node, "", &mut ours_paths)?;
    }
    for node in &vanilla[0].children {
        walk(vanilla, *node, "", &mut vanilla_paths)?;
    }
    let mut matched = 0;
    let mut differ = 0;
    let mut report = Vec::new();
    for (path, index) in &ours_paths {
        let ours_node = &ours[*index];
        let Some(&vanilla_index) = vanilla_paths.get(path) else {
            differ += 1;
            report.push(format!(
                "MISSING-IN-VANILLA {path} ours: {}",
                ours_node.signature(ours)
            ));
            continue;
        };
        let vanilla_node = &vanilla[vanilla_index];
        if ours_node.signature(ours) == vanilla_node.signature(vanilla) {
            matched += 1;
        } else {
            differ += 1;
            report.push(format!(
                "DIFF {path}\n    ours:    {}\n    vanilla: {}",
                ours_node.signature(ours),
                vanilla_node.signature(vanilla)
            ));
        }
        // Child-count differences are structural debt, reported once per node.
        if ours_node.children.len() != vanilla_node.children.len() {
            report.push(format!(
                "CHILDREN {path}: ours={} vanilla={}",
                ours_node.children.len(),
                vanilla_node.children.len()
            ));
        }
    }
    Ok((matched, differ, report))
}

/// Prints one line per subtree node: `<path>\t<hex of the node bytes>`. Used to
/// read the exact vanilla node headers (a trace input, never committed).
fn dump(nodes: &[Node]) -> Result<(), TreeError> {
    let mut paths: BTreeMap<String, usize> = BTreeMap::new();
    for node in &nodes[0].children {
        walk(nodes, *node, "", &mut paths)?;
    }
    for (path, index) in &paths {
        let hex: String = nodes[*index]
            .raw
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        println!("{path}\t{hex}\t{}", nodes[*index].signature(nodes));
    }
    Ok(())
}

fn main() -> Result<(), TreeError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--dump") {
        let Some(path) = args.get(1) else {
            return Err("usage: command_tree --dump <trace.jsonl>".into());
        };
        return dump(&decode(&tree_payload(path)?)?);
    }
    let [vanilla_path, ours_path] = args.as_slice() else {
        return Err("usage: command_tree <vanilla.jsonl> <ours.jsonl>".into());
    };
    let vanilla = decode(&tree_payload(vanilla_path)?)?;
    let ours = decode(&tree_payload(ours_path)?)?;
    println!(
        "vanilla nodes={} root children={}; ours nodes={} root children={}",
        vanilla.len(),
        vanilla[0].children.len(),
        ours.len(),
        ours[0].children.len()
    );
    let (matched, differ, report) = compare(&vanilla, &ours)?;
    for line in &report {
        println!("{line}");
    }
    println!("available nodes: {matched} match, {differ} differ");
    if differ == 0 {
        println!("RESULT: every declared node header matches the vanilla tree");
    } else {
        println!("RESULT: {differ} declared node headers differ (see above)");
    }
    Ok(())
}
