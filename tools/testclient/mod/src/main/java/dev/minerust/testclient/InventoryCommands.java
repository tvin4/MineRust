package dev.minerust.testclient;

import java.util.concurrent.CompletableFuture;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;

import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.inventory.InventoryScreen;
import net.minecraft.world.inventory.ContainerInput;
import net.minecraft.world.item.ItemStack;

/**
 * Survival interaction commands (Шаг 40a): {@code container_open},
 * {@code container_close}, {@code container_click}, {@code use_item} and
 * {@code drop}.
 *
 * <p>Every command uses the client's real input path, so the vanilla client
 * builds and sends the genuine serverbound packet; none is constructed here:
 * <ul>
 *   <li>opening the player inventory is the exact {@code keyInventory} branch
 *       ({@code Gui.setScreen(new InventoryScreen(player))});</li>
 *   <li>closing calls {@code LocalPlayer.closeContainer()}, which sends
 *       {@code ServerboundContainerClosePacket};</li>
 *   <li>a slot click calls
 *       {@code MultiPlayerGameMode.handleContainerInput(...)}, the method the
 *       container screen calls, which sends
 *       {@code ServerboundContainerClickPacket} with the current state id;</li>
 *   <li>{@code use_item} holds {@code keyUse} through {@code KeyMapping}, the
 *       same path the use key uses;</li>
 *   <li>{@code drop} calls {@code MultiPlayerGameMode.dropItem(player, all)},
 *       the Q / Ctrl+Q path, which sends {@code player_action}
 *       {@code DROP_ITEM}/{@code DROP_ALL_ITEMS}.</li>
 * </ul>
 */
final class InventoryCommands {
	/** Client tick rate (50 ms); used for use_item and its release. */
	private static final int MS_PER_TICK = 50;
	/** The control socket lifts its wait for use_item up to 20 s. */
	private static final long USE_ITEM_MAX_MS = 20000;

	private final Minecraft minecraft;
	private final TickQueue ticks;

	InventoryCommands(Minecraft minecraft, TickQueue ticks) {
		this.minecraft = minecraft;
		this.ticks = ticks;
	}

	/** Registers the survival interaction commands. */
	void register(CommandDispatcher dispatcher) {
		dispatcher.register("container_open", args -> CompletableFuture.completedFuture(containerOpen(args)));
		dispatcher.register("container_close", args -> CompletableFuture.completedFuture(containerClose()));
		dispatcher.register("container_click", args -> CompletableFuture.completedFuture(containerClick(args)));
		dispatcher.register("use_item", this::useItem);
		dispatcher.register("drop", args -> CompletableFuture.completedFuture(drop(args)));
		dispatcher.register("respawn", args -> CompletableFuture.completedFuture(respawn()));
		// Step 47b: the window id and state id the client would put in a click.
		dispatcher.register("state", args -> CompletableFuture.completedFuture(state()));
	}

	/** Opens the player inventory through the E-key branch. */
	private JsonElement containerOpen(JsonObject args) {
		LocalPlayerCheck.requireInGame(minecraft);
		minecraft.gui.setScreen(new InventoryScreen(minecraft.player));
		JsonObject out = new JsonObject();
		out.addProperty("opened", true);
		out.addProperty("screen", screenName());
		return out;
	}

	/** Closes the current container; the client sends container_close. */
	private JsonElement containerClose() {
		LocalPlayerCheck.requireInGame(minecraft);
		minecraft.player.closeContainer();
		JsonObject out = new JsonObject();
		out.addProperty("closed", true);
		out.addProperty("screen", screenName());
		return out;
	}

	/**
	 * Reads the client's current menu window id and state id — the values
	 * {@code handleContainerInput} puts into a serverbound click. Step 47b uses
	 * it to click only once the client and the server agree on the state.
	 */
	private JsonElement state() {
		LocalPlayerCheck.requireInGame(minecraft);
		JsonObject out = new JsonObject();
		out.addProperty("containerId", minecraft.player.containerMenu.containerId);
		out.addProperty("stateId", minecraft.player.containerMenu.getStateId());
		out.addProperty("screen", screenName());
		return out;
	}

	/**
	 * Clicks one slot of the current container menu.
	 *
	 * <p>Args: {@code slot} (menu slot id), {@code button} (0/1 for pickup,
	 * 0 for quick-move, 0..8 for swap, 0/1 for throw, 2 for clone),
	 * {@code mode} = pick/quick_move/swap/throw/clone/quick_craft/pickup_all.
	 */
	private JsonElement containerClick(JsonObject args) {
		LocalPlayerCheck.requireInGame(minecraft);
		int slot = Json.requireInt(args, "slot", "container_click needs the menu slot");
		int button = Json.requireInt(args, "button", "container_click needs the button");
		String mode = Json.requireString(args, "mode",
				"container_click needs mode pick/quick_move/swap/throw/clone/quick_craft/pickup_all");
		ContainerInput input = input(mode);
		int containerId = minecraft.player.containerMenu.containerId;
		minecraft.gameMode.handleContainerInput(containerId, slot, button, input, minecraft.player);
		JsonObject out = new JsonObject();
		out.addProperty("containerId", containerId);
		out.addProperty("slot", slot);
		out.addProperty("button", button);
		out.addProperty("mode", input.name().toLowerCase());
		out.addProperty("screen", screenName());
		return out;
	}

	/**
	 * Holds the use key for {@code ms} milliseconds and answers when the key is
	 * released. The held item must be non-empty (food is the intended use).
	 */
	private CompletableFuture<JsonElement> useItem(JsonObject args) {
		LocalPlayerCheck.requireInGame(minecraft);
		long ms = Math.max(MS_PER_TICK, Math.min(USE_ITEM_MAX_MS, Json.optLong(args, "ms", 1000)));
		ItemStack held = minecraft.player.getMainHandItem();
		if (held.isEmpty()) {
			throw new IllegalStateException("use_item: the main hand is empty");
		}
		KeyMapping use = minecraft.options.keyUse;
		use.setDown(true);
		KeyMapping.click(use.getDefaultKey());
		CompletableFuture<JsonElement> future = new CompletableFuture<>();
		int delay = Math.max(1, (int) (ms / MS_PER_TICK));
		ticks.schedule(delay, () -> {
			use.setDown(false);
			JsonObject out = new JsonObject();
			out.addProperty("ms", ms);
			out.addProperty("item", ItemStacks.itemId(held));
			out.addProperty("usingItem", minecraft.player != null && minecraft.player.isUsingItem());
			future.complete(out);
		});
		return future;
	}

	/** Drops the held stack, or the whole stack with {@code all:true}. */
	private JsonElement drop(JsonObject args) {
		LocalPlayerCheck.requireInGame(minecraft);
		boolean all = Json.optBool(args, "all", false);
		ItemStack held = minecraft.player.getMainHandItem();
		JsonObject out = new JsonObject();
		out.addProperty("all", all);
		out.addProperty("item", ItemStacks.itemId(held));
		out.addProperty("count", held.getCount());
		minecraft.gameMode.dropItem(minecraft.player, all);
		return out;
	}

	/**
	 * Sends the death-screen respawn through {@code LocalPlayer.respawn()},
	 * which is the exact call the respawn button makes
	 * ({@code ServerboundClientCommandPacket(PERFORM_RESPAWN)}).
	 */
	private JsonElement respawn() {
		LocalPlayerCheck.requireInGame(minecraft);
		boolean wasDead = minecraft.player.isDeadOrDying();
		minecraft.player.respawn();
		JsonObject out = new JsonObject();
		out.addProperty("wasDead", wasDead);
		out.addProperty("sent", true);
		return out;
	}

	/** Maps the documented mode names onto the 26.3 ContainerInput enum. */	private static ContainerInput input(String mode) {
		return switch (mode.toLowerCase()) {
			case "pick", "pickup" -> ContainerInput.PICKUP;
			case "quick_move", "quick-move", "shift" -> ContainerInput.QUICK_MOVE;
			case "swap" -> ContainerInput.SWAP;
			case "throw", "drop" -> ContainerInput.THROW;
			case "clone" -> ContainerInput.CLONE;
			case "quick_craft", "quick-craft" -> ContainerInput.QUICK_CRAFT;
			case "pickup_all", "pickup-all" -> ContainerInput.PICKUP_ALL;
			default -> throw new IllegalArgumentException("unknown container_click mode: " + mode);
		};
	}

	/** Current screen's simple class name, or "none". */
	private String screenName() {
		return minecraft.gui.screen() == null ? "none" : minecraft.gui.screen().getClass().getSimpleName();
	}
}
