package dev.minerust.testclient;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.concurrent.CompletableFuture;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;

import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.world.entity.Entity;
import net.minecraft.world.entity.item.ItemEntity;
import net.minecraft.world.item.ItemStack;

/**
 * Read-only survival snapshots (Шаг 40a): {@code inventory}, {@code items} and
 * {@code vitals}.
 *
 * <p>These are facts the client itself holds after the server's packets were
 * applied, not a second model: the 46 player-inventory menu slots, the carried
 * (cursor) stack, nearby {@link ItemEntity} instances with their synced
 * position/motion/stack, and the player's health/food/death state. Only public
 * 26.3 APIs are used.
 */
final class SurvivalReadCommands {
	private final Minecraft minecraft;

	SurvivalReadCommands(Minecraft minecraft) {
		this.minecraft = minecraft;
	}

	/** Registers the three read commands. */
	void register(CommandDispatcher dispatcher) {
		dispatcher.register("inventory", args -> CompletableFuture.completedFuture(inventory()));
		dispatcher.register("items", args -> CompletableFuture.completedFuture(items(args)));
		dispatcher.register("vitals", args -> CompletableFuture.completedFuture(vitals()));
	}

	/** All 46 player-inventory menu slots plus the cursor stack. */
	private JsonElement inventory() {
		LocalPlayerCheck.requireInGame(minecraft);
		LocalPlayer player = minecraft.player;
		JsonObject out = new JsonObject();
		out.addProperty("containerId", player.containerMenu.containerId);
		out.addProperty("containerSlots", player.containerMenu.slots.size());
		out.addProperty("screen", minecraft.gui.screen() == null ? "none"
				: minecraft.gui.screen().getClass().getSimpleName());
		out.addProperty("selectedSlot", player.getInventory().getSelectedSlot());
		out.add("carried", ItemStacks.toJson(player.containerMenu.getCarried()));
		JsonArray slots = new JsonArray();
		for (int i = 0; i < player.inventoryMenu.slots.size(); i++) {
			var slot = player.inventoryMenu.slots.get(i);
			JsonObject entry = new JsonObject();
			entry.addProperty("slot", slot.index);
			entry.addProperty("menuIndex", i);
			entry.add("stack", ItemStacks.toJson(slot.getItem()));
			slots.add(entry);
		}
		out.add("slots", slots);
		return out;
	}

	/** Item entities currently rendered by this client within {@code radius}. */
	private JsonElement items(JsonObject args) {
		LocalPlayerCheck.requireInGame(minecraft);
		LocalPlayer player = minecraft.player;
		ClientLevel level = minecraft.level;
		double radius = Math.max(0.0, Math.min(128.0, Json.optDouble(args, "radius", 16.0)));
		double radiusSq = radius * radius;
		List<ItemEntity> found = new ArrayList<>();
		if (level != null) {
			for (Entity entity : level.entitiesForRendering()) {
				if (!(entity instanceof ItemEntity item)) {
					continue;
				}
				double dx = item.getX() - player.getX();
				double dy = item.getY() - player.getY();
				double dz = item.getZ() - player.getZ();
				if (dx * dx + dy * dy + dz * dz <= radiusSq) {
					found.add(item);
				}
			}
		}
		found.sort(Comparator.comparingInt(Entity::getId));
		JsonArray list = new JsonArray();
		for (ItemEntity item : found) {
			JsonObject entry = new JsonObject();
			entry.addProperty("entityId", item.getId());
			Identifier type = BuiltInRegistries.ENTITY_TYPE.getKey(item.getType());
			entry.addProperty("type", type == null ? "unknown" : type.toString());
			entry.addProperty("age", item.getAge());
			JsonObject pos = new JsonObject();
			pos.addProperty("x", item.getX());
			pos.addProperty("y", item.getY());
			pos.addProperty("z", item.getZ());
			entry.add("pos", pos);
			JsonObject motion = new JsonObject();
			motion.addProperty("x", item.getDeltaMovement().x);
			motion.addProperty("y", item.getDeltaMovement().y);
			motion.addProperty("z", item.getDeltaMovement().z);
			entry.add("motion", motion);
			entry.add("stack", ItemStacks.toJson(item.getItem()));
			list.add(entry);
		}
		JsonObject out = new JsonObject();
		out.addProperty("radius", radius);
		out.addProperty("count", found.size());
		out.add("items", list);
		return out;
	}

	/** Health, food, saturation, use state and death state. */
	private JsonElement vitals() {
		LocalPlayerCheck.requireInGame(minecraft);
		LocalPlayer player = minecraft.player;
		JsonObject out = new JsonObject();
		out.addProperty("health", player.getHealth());
		out.addProperty("maxHealth", player.getMaxHealth());
		out.addProperty("absorption", player.getAbsorptionAmount());
		out.addProperty("food", player.getFoodData().getFoodLevel());
		out.addProperty("saturation", player.getFoodData().getSaturationLevel());
		out.addProperty("dead", player.isDeadOrDying());
		out.addProperty("alive", player.isAlive());
		out.addProperty("deathTime", player.deathTime);
		out.addProperty("showDeathScreen", player.shouldShowDeathScreen());
		out.addProperty("gameMode", minecraft.gameMode.getPlayerMode().getSerializedName());
		out.addProperty("usingItem", player.isUsingItem());
		out.addProperty("useItemRemainingTicks", player.getUseItemRemainingTicks());
		out.addProperty("ticksUsingItem", player.getTicksUsingItem());
		out.add("useItem", ItemStacks.toJson(player.getUseItem()));
		out.addProperty("xpLevel", player.experienceLevel);
		JsonObject pos = new JsonObject();
		pos.addProperty("x", player.getX());
		pos.addProperty("y", player.getY());
		pos.addProperty("z", player.getZ());
		out.add("pos", pos);
		return out;
	}
}
