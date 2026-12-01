package dev.minerust.testclient;

import java.io.File;
import java.util.concurrent.CompletableFuture;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.ConnectScreen;
import net.minecraft.client.multiplayer.ClientSuggestionProvider;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.multiplayer.resolver.ServerAddress;
import net.minecraft.client.Screenshot;
import net.minecraft.network.chat.Component;
import net.minecraft.network.protocol.game.ServerboundCommandSuggestionPacket;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.mojang.brigadier.ParseResults;
import com.mojang.brigadier.suggestion.Suggestion;
import com.mojang.brigadier.suggestion.Suggestions;
import com.mojang.blaze3d.platform.NativeImage;

/**
 * Session commands (stage B4): {@code connect}, {@code disconnect},
 * {@code wait}, {@code chat}, {@code command}, {@code completion},
 * {@code suggest} and {@code screenshot}.
 *
 * <p>All of them go through public client APIs only:
 * {@link ConnectScreen#startConnecting} (the same entry the multiplayer
 * screen uses), {@code Minecraft.disconnectWithSavingScreen()},
 * {@code ClientPacketListener.sendChat} (the chat input path) and
 * {@code ClientPacketListener.sendCommand} (the chat-command path),
 * {@code Screenshot.takeScreenshot} (the F2 path) and a tick-scheduled
 * completion for {@code wait} (the client thread must never block).
 */
final class SessionCommands {
	/** Client tick rate (50 ms); used for the wait conversion. */
	private static final int MS_PER_TICK = 50;
	/** Upper bound for one wait (socket timeout is 30 s). */
	private static final long WAIT_MAX_MS = 20000;

	private final Minecraft minecraft;
	private final TickQueue ticks;
	/** Sequence number for default screenshot file names. */
	private int screenshotIndex;

	SessionCommands(Minecraft minecraft, TickQueue ticks) {
		this.minecraft = minecraft;
		this.ticks = ticks;
	}

	/** Registers the B4 commands on the dispatcher. */
	void register(CommandDispatcher dispatcher) {
		dispatcher.register("connect", args -> CompletableFuture.completedFuture(connect(args)));
		dispatcher.register("disconnect", args -> {
			// disconnectFromWorld is the multiplayer "Disconnect" button path;
			// disconnectWithSavingScreen (attempt 1) nulled the player but
			// left the server connection open until keepalive timeout.
			minecraft.disconnectFromWorld(Component.nullToEmpty("testclient disconnect"));
			JsonObject out = new JsonObject();
			out.addProperty("disconnecting", true);
			return CompletableFuture.completedFuture(out);
		});
		dispatcher.register("wait", this::wait);
		dispatcher.register("chat", args -> CompletableFuture.completedFuture(chat(args)));
		dispatcher.register("command", args -> CompletableFuture.completedFuture(command(args)));
		dispatcher.register("completion", this::completion);
		dispatcher.register("suggest", args -> CompletableFuture.completedFuture(suggest(args)));
		dispatcher.register("screenshot", this::screenshot);
	}

	/**
	 * connect: joins a server through the multiplayer screen path.
	 *
	 * <p>Args: {@code host} - address without port; {@code port} - optional
	 * (default 25565). The fifth startConnecting argument is false and the
	 * TransferState is {@code null}: a non-null transfer state makes the
	 * client send intention 3 (transfer), which the server closes; null is the
	 * ordinary multiplayer login (SOURCE: signatures only, verified live by the
	 * handshake intention in the server log).
	 */
	private JsonElement connect(JsonObject args) {
		String host = Json.requireString(args, "host", "connect needs host (and optional port)");
		int port = (int) Json.optLong(args, "port", 25565);
		ServerAddress address = args.has("port")
				? new ServerAddress(host, port)
				: ServerAddress.parseString(host);
		ServerData data = new ServerData("testclient", address.toString(), ServerData.Type.OTHER);
		// 26.3 has no public Minecraft.screen accessor; null parent screen
		// (SOURCE: signatures only, unverified - ConnectScreen sets itself).
		ConnectScreen.startConnecting(
				null,
				minecraft,
				address,
				data,
				false,
				null);
		JsonObject out = new JsonObject();
		out.addProperty("host", address.getHost());
		out.addProperty("port", address.getPort());
		return out;
	}

	/**
	 * wait: completes the response after {@code ms} of real client ticks,
	 * so the world keeps ticking while the caller waits.
	 *
	 * <p>Args: {@code ms} - duration (default 1000, max 20000).
	 */
	private CompletableFuture<JsonElement> wait(JsonObject args) {
		long ms = Math.min(WAIT_MAX_MS, Json.optLong(args, "ms", 1000));
		CompletableFuture<JsonElement> future = new CompletableFuture<>();
		int delay = Math.max(1, (int) (ms / MS_PER_TICK));
		ticks.schedule(delay, () -> {
			JsonObject out = new JsonObject();
			out.addProperty("ms", ms);
			future.complete(out);
		});
		return future;
	}

	/**
	 * chat: sends a plain chat message through the client's own chat path
	 * ({@code ClientPacketListener.sendChat}, what the chat screen calls for a
	 * line without a leading slash). The server's reply arrives later as chat,
	 * not here.
	 */
	private JsonElement chat(JsonObject args) throws Exception {
		LocalPlayerCheck.requireInGame(minecraft);
		String text = Json.requireString(args, "text", "chat needs text");
		minecraft.player.connection.sendChat(text);
		JsonObject out = new JsonObject();
		out.addProperty("sent", text);
		return out;
	}

	/**
	 * command: runs a chat command through the client's own chat path
	 * ({@code ClientPacketListener.sendCommand}). A leading {@code /} is
	 * optional. The server's reply arrives later as chat, not here.
	 */
	private JsonElement command(JsonObject args) throws Exception {
		LocalPlayerCheck.requireInGame(minecraft);
		String text = Json.requireString(args, "text", "command needs text");
		if (text.startsWith("/")) {
			text = text.substring(1);
		}
		minecraft.player.connection.sendCommand(text);
		JsonObject out = new JsonObject();
		out.addProperty("sent", text);
		return out;
	}

	/**
	 * suggest: asks the server to tab-complete {@code text} by sending the
	 * same {@code ServerboundCommandSuggestionPacket} the vanilla chat screen
	 * sends (step 31a.2). The answer arrives as
	 * {@code ClientboundCommandSuggestionsPacket} and is read from the wire
	 * trace, not here.
	 *
	 * <p>Args: {@code text} - the full text, leading {@code /} included;
	 * {@code id} - optional request id (default 0).
	 */
	private JsonElement suggest(JsonObject args) throws Exception {
		LocalPlayerCheck.requireInGame(minecraft);
		String text = Json.requireString(args, "text", "suggest needs text");
		int id = args.has("id") ? args.get("id").getAsInt() : 0;
		minecraft.player.connection.send(new ServerboundCommandSuggestionPacket(id, text));
		JsonObject out = new JsonObject();
		out.addProperty("sent", text);
		out.addProperty("id", id);
		return out;
	}

	/**
	 * completion: runs the client's own tab-completion path for {@code text}
	 * (step 32a). It is the same two calls the chat screen's
	 * {@code CommandSuggestions} makes — {@code getCommands().parse(text,
	 * getSuggestionsProvider())} and {@code getCompletionSuggestions(parse,
	 * cursor)} — so a command, a game mode or a player name the client can
	 * resolve from its tree/player list is filled locally, while an argument
	 * whose provider is the default ask-server one makes the client send
	 * {@code ServerboundCommandSuggestionPacket} and completes with the
	 * server's answer. The wire trace shows which of the two happened; the
	 * result here is the merged list the chat screen would render.
	 *
	 * <p>The public client API has no way to open the chat screen and press
	 * Tab itself (the screen and {@code CommandSuggestions} are constructed by
	 * the GUI), so this is the closest public entry point. It is not a
	 * simulation: the dispatcher and provider are the live connection's own.
	 *
	 * <p>Args: {@code text} - the full text, leading {@code /} included.
	 */
	private CompletableFuture<JsonElement> completion(JsonObject args) {
		LocalPlayerCheck.requireInGame(minecraft);
		String text = Json.requireString(args, "text", "completion needs text");
		// The chat screen strips the leading `/` before parsing (vanilla
		// CommandSuggestions.updateCommandInfo skips it), so the dispatcher
		// sees `time set `, not `/time set `. Parsing the slash itself fails
		// and yields an empty list for every command.
		String body = text.startsWith("/") ? text.substring(1) : text;
		com.mojang.brigadier.CommandDispatcher<ClientSuggestionProvider> dispatcher =
				minecraft.player.connection.getCommands();
		ClientSuggestionProvider source = minecraft.player.connection.getSuggestionsProvider();
		ParseResults<ClientSuggestionProvider> parse = dispatcher.parse(body, source);
		CompletableFuture<Suggestions> pending = dispatcher.getCompletionSuggestions(parse, body.length());
		CompletableFuture<JsonElement> future = new CompletableFuture<>();
		pending.whenComplete((result, error) -> {
			if (error != null) {
				future.completeExceptionally(error);
				return;
			}
			JsonObject out = new JsonObject();
			out.addProperty("text", text);
			JsonArray list = new JsonArray();
			for (Suggestion suggestion : result.getList()) {
				list.add(suggestion.getText());
			}
			out.add("suggestions", list);
			out.addProperty("start", result.getRange().getStart());
			out.addProperty("length", result.getRange().getEnd() - result.getRange().getStart());
			future.complete(out);
		});
		return future;
	}

	/**
	 * screenshot: captures the main render target through the F2 screenshot
	 * path and writes it to {@code <gameDir>/screenshots/<name>.png}
	 * (default name {@code testclient-<n>}).
	 *
	 * <p>Args: {@code name} - optional file name without extension.
	 */
	private CompletableFuture<JsonElement> screenshot(JsonObject args) {
		String name = args.has("name") ? args.get("name").getAsString()
				: "testclient-" + (++screenshotIndex);
		File screenshots = new File(minecraft.gameDirectory, Screenshot.SCREENSHOT_DIR);
		File target = new File(screenshots, name + ".png");
		CompletableFuture<JsonElement> future = new CompletableFuture<>();
		Screenshot.takeScreenshot(minecraft.gameRenderer.mainRenderTarget(), image -> {
			try {
				writeAndComplete(image, target, future);
			} catch (Exception error) {
				future.completeExceptionally(error);
			}
		});
		return future;
	}

	/** Writes the captured frame and completes the response with the path. */
	private void writeAndComplete(NativeImage image, File target, CompletableFuture<JsonElement> future)
			throws Exception {
		try (NativeImage frame = image) {
			target.getParentFile().mkdirs();
			frame.writeToFile(target);
		}
		JsonObject out = new JsonObject();
		out.addProperty("file", target.getPath());
		out.addProperty("exists", target.isFile());
		future.complete(out);
	}
}
