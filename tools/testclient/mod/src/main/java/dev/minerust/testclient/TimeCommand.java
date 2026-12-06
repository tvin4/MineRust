package dev.minerust.testclient;

import java.util.concurrent.CompletableFuture;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;

import net.minecraft.client.Minecraft;

/**
 * {@code time}: the client's world clock (Шаг 38b).
 *
 * <p>Returns the world age and the day clock the client currently sees, so S29
 * can prove the server's {@code set_time} reaches the real client and that
 * {@code advance_time=false} freezes the day clock while the world age keeps
 * growing.
 *
 * <p>Command: {@code {"cmd":"time"}}. Result: {@code {"gameTime":N,"dayTime":N}}.
 */
final class TimeCommand {
	private final Minecraft minecraft;

	TimeCommand(Minecraft minecraft) {
		this.minecraft = minecraft;
	}

	void register(CommandDispatcher dispatcher) {
		dispatcher.register("time", this::read);
	}

	private CompletableFuture<JsonElement> read(JsonObject args) {
		LocalPlayerCheck.requireInGame(minecraft);
		JsonObject out = new JsonObject();
		out.addProperty("gameTime", minecraft.level.getGameTime());
		out.addProperty("dayTime", minecraft.level.getOverworldClockTime());
		return CompletableFuture.completedFuture(out);
	}
}