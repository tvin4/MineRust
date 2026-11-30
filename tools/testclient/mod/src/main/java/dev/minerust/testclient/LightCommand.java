package dev.minerust.testclient;

import java.util.concurrent.CompletableFuture;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;

import net.minecraft.client.Minecraft;
import net.minecraft.core.BlockPos;
import net.minecraft.world.level.LightLayer;

/**
 * {@code light}: the sky and block light levels of arbitrary cells, read
 * through the public {@code Level.getBrightness(LightLayer, BlockPos)} API.
 *
 * <p>This is the fact source for the step-29a.1 client check: the same point
 * is probed against the vanilla server and against our server, and the two
 * readings must agree level for level. The value is the engine's stored light
 * (not the time-of-day brightness), so it does not depend on the clock.
 *
 * <p>Command: {@code {"cmd":"light","args":{"points":[{"name":"open",
 * "x":1,"y":2,"z":3}, ...]}}}. The result repeats each point with
 * {@code sky}, {@code block} and {@code seeSky}.
 */
final class LightCommand {
	private final Minecraft minecraft;

	LightCommand(Minecraft minecraft) {
		this.minecraft = minecraft;
	}

	void register(CommandDispatcher dispatcher) {
		dispatcher.register("light", this::read);
	}

	private CompletableFuture<JsonElement> read(JsonObject args) {
		LocalPlayerCheck.requireInGame(minecraft);
		JsonElement pointsArg = args.get("points");
		if (pointsArg == null || !pointsArg.isJsonArray()) {
			throw new IllegalArgumentException("light: missing \"points\" array");
		}
		JsonArray readings = new JsonArray();
		for (JsonElement element : pointsArg.getAsJsonArray()) {
			if (!element.isJsonObject()) {
				throw new IllegalArgumentException("light: every point must be an object");
			}
			JsonObject point = element.getAsJsonObject();
			String name = point.has("name") ? point.get("name").getAsString() : "";
			int x = Json.requireInt(point, "x", "light: point needs x/y/z");
			int y = Json.requireInt(point, "y", "light: point needs x/y/z");
			int z = Json.requireInt(point, "z", "light: point needs x/y/z");
			BlockPos pos = new BlockPos(x, y, z);
			JsonObject out = new JsonObject();
			out.addProperty("name", name);
			out.addProperty("x", x);
			out.addProperty("y", y);
			out.addProperty("z", z);
			out.addProperty("sky", minecraft.level.getBrightness(LightLayer.SKY, pos));
			out.addProperty("block", minecraft.level.getBrightness(LightLayer.BLOCK, pos));
			out.addProperty("seeSky", minecraft.level.canSeeSky(pos));
			readings.add(out);
		}
		JsonObject result = new JsonObject();
		result.add("points", readings);
		return CompletableFuture.completedFuture(result);
	}
}