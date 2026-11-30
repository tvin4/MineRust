package dev.minerust.testclient;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.concurrent.CompletableFuture;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;

import net.minecraft.client.Minecraft;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.level.block.Block;
import net.minecraft.world.level.block.state.BlockState;
import net.minecraft.world.level.block.state.properties.Property;

/**
 * {@code lightprops}: writes every block state's light emission, light
 * dampening (the opacity the light engine subtracts) and permeability to a
 * JSON file.
 *
 * <p>This is the data source for the stage-1 block-light engine (step 29c):
 * {@code reports/blocks.json} carries state ids and properties but neither the
 * emission nor the opacity. Values come from the public game API only:
 *
 * <ul>
 *   <li>{@link BlockState#getLightEmission()} - the light level the state
 *       emits (0..15);</li>
 *   <li>{@link BlockState#getLightDampening()} - how much light the state
 *       subtracts when light passes through it;</li>
 *   <li>{@link BlockState#isLightPermeable()} - whether light may pass at
 *       all;</li>
 *   <li>{@link BlockState#propagatesSkylightDown()} - whether skylight reaches
 *       the cell below (stage 2 input, recorded now).</li>
 * </ul>
 *
 * <p>The file stays outside the repository (E:/MineRust-data/reports).
 * Command: {@code {"cmd":"lightprops","args":{"path":"<file>"}}}; the result
 * carries the counts and the path.
 */
final class LightPropsCommand {
	private final Minecraft minecraft;

	LightPropsCommand(Minecraft minecraft) {
		this.minecraft = minecraft;
	}

	void register(CommandDispatcher dispatcher) {
		dispatcher.register("lightprops", this::write);
	}

	private CompletableFuture<JsonElement> write(JsonObject args) throws Exception {
		String path = Json.requireString(args, "path", "lightprops: missing path");
		if (minecraft.level == null) {
			throw new IllegalStateException("lightprops: the client is not in a world");
		}
		JsonObject states = new JsonObject();
		int count = 0;
		for (BlockState state : Block.BLOCK_STATE_REGISTRY) {
			if (state == null) {
				continue;
			}
			count++;
			JsonObject entry = new JsonObject();
			entry.addProperty("block", BuiltInRegistries.BLOCK.getKey(state.getBlock()).toString());
			JsonObject props = new JsonObject();
			state.getValues().forEach(value -> props.addProperty(
					value.property().getName(), value.valueName()));
			entry.add("props", props);
			entry.addProperty("emission", state.getLightEmission());
			entry.addProperty("dampening", state.getLightDampening());
			entry.addProperty("permeable", state.isLightPermeable());
			entry.addProperty("propagatesSky", state.propagatesSkylightDown());
			states.add(Integer.toString(Block.getId(state)), entry);
		}

		JsonObject report = new JsonObject();
		report.addProperty("source",
				"BlockState.getLightEmission()/getLightDampening()/isLightPermeable()/propagatesSkylightDown()");
		report.addProperty("states", count);
		report.add("statesById", states);
		Files.writeString(Path.of(path), report.toString(), StandardCharsets.UTF_8);

		JsonObject result = new JsonObject();
		result.addProperty("path", path);
		result.addProperty("states", count);
		return CompletableFuture.completedFuture(result);
	}
}
