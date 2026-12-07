package dev.minerust.testclient;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.concurrent.CompletableFuture;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;

import net.minecraft.client.Minecraft;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.resources.Identifier;
import net.minecraft.world.item.Item;
import net.minecraft.world.item.ItemStack;

/**
 * {@code items_report}: writes every item's protocol id, default max stack size
 * and max damage to a JSON file.
 *
 * <p>This is the data source the survival-core server needs for stack limits
 * and durability (Шаг 41): {@code reports/registries.json} maps item names to
 * protocol ids but carries no stack size or durability, so the merge/split and
 * click rules cannot be implemented from the reports alone. Every value comes
 * from the public item API:
 *
 * <ul>
 *   <li>{@code Item.getId(Item)} — the network id (the same space
 *       {@code registries.json} uses).</li>
 *   <li>{@code BuiltInRegistries.ITEM.getKey(Item)} — the namespaced name.</li>
 *   <li>{@code Item.getDefaultMaxStackSize()} — 64/16/1 by item; this is the
 *       limit the merge and quick-move rules use.</li>
 *   <li>{@code new ItemStack(Item).getMaxDamage()} — the durability of a
 *       damageable item, 0 when it cannot take damage.</li>
 * </ul>
 *
 * <p>The file stays outside the repository (E:/MineRust-data/reports).
 * Command: {@code {"cmd":"items_report","args":{"path":"<file>"}}}; the result
 * carries the count and the path.
 */
final class ItemReportCommand {
	private final Minecraft minecraft;

	ItemReportCommand(Minecraft minecraft) {
		this.minecraft = minecraft;
	}

	void register(CommandDispatcher dispatcher) {
		dispatcher.register("items_report", this::write);
	}

	private CompletableFuture<JsonElement> write(JsonObject args) {
		String path = args.has("path") && args.get("path").isJsonPrimitive()
				? args.get("path").getAsString()
				: "";
		if (path.isBlank()) {
			throw new IllegalArgumentException("items_report: missing \"path\"");
		}
		if (minecraft.level == null) {
			throw new IllegalStateException("items_report: the client is not in a world");
		}

		JsonObject items = new JsonObject();
		int count = 0;
		for (Item item : BuiltInRegistries.ITEM) {
			if (item == null) {
				continue;
			}
			Identifier name = BuiltInRegistries.ITEM.getKey(item);
			ItemStack stack = new ItemStack(item);
			JsonObject entry = new JsonObject();
			entry.addProperty("id", Item.getId(item));
			entry.addProperty("max_stack", item.getDefaultMaxStackSize());
			entry.addProperty("max_damage", stack.getMaxDamage());
			items.add(name.toString(), entry);
			count++;
		}

		JsonObject report = new JsonObject();
		report.addProperty("source",
				"BuiltInRegistries.ITEM, Item.getId, Item.getDefaultMaxStackSize, ItemStack.getMaxDamage");
		report.add("entries", items);
		report.addProperty("count", count);

		try {
			Files.writeString(Path.of(path), report.toString(), StandardCharsets.UTF_8);
		} catch (Exception err) {
			throw new IllegalStateException("items_report: could not write " + path + ": " + err.getMessage(), err);
		}

		JsonObject result = new JsonObject();
		result.addProperty("path", path);
		result.addProperty("count", count);
		return CompletableFuture.completedFuture(result);
	}
}
