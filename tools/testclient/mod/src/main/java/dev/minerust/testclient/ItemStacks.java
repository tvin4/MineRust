package dev.minerust.testclient;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;

import com.google.gson.JsonObject;

import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.core.component.DataComponentType;
import net.minecraft.core.component.TypedDataComponent;
import net.minecraft.resources.Identifier;
import net.minecraft.world.item.ItemStack;

/**
 * Shared JSON view of an {@link ItemStack} for the survival read commands.
 *
 * <p>Only public 26.3 APIs: {@code getItem}, {@code getCount},
 * {@code getDamageValue}, {@code getMaxDamage} and
 * {@code getComponents().stream()} (the component values are rendered with
 * their own {@code toString}; the exact value codec is not needed for a
 * trace/state snapshot). Component entries are sorted by their registry id so
 * two snapshots of the same stack produce the same JSON order.
 */
final class ItemStacks {
	private ItemStacks() {
	}

	/** One stack: id, count, damage, max damage and every data component. */
	static JsonObject toJson(ItemStack stack) {
		JsonObject out = new JsonObject();
		out.addProperty("id", itemId(stack));
		out.addProperty("count", stack.getCount());
		out.addProperty("empty", stack.isEmpty());
		out.addProperty("damage", stack.getDamageValue());
		out.addProperty("maxDamage", stack.getMaxDamage());
		JsonObject components = new JsonObject();
		List<TypedDataComponent<?>> entries = new ArrayList<>(stack.getComponents().stream().toList());
		entries.sort(Comparator.comparing(entry -> componentId(entry.type())));
		for (TypedDataComponent<?> entry : entries) {
			components.addProperty(componentId(entry.type()), String.valueOf(entry.value()));
		}
		out.add("components", components);
		return out;
	}

	/** Registry id of the stack's item ({@code minecraft:air} when empty). */
	static String itemId(ItemStack stack) {
		Identifier id = BuiltInRegistries.ITEM.getKey(stack.getItem());
		return id == null ? "unknown" : id.toString();
	}

	private static String componentId(DataComponentType<?> type) {
		Identifier id = BuiltInRegistries.DATA_COMPONENT_TYPE.getKey(type);
		return id == null ? "unknown" : id.toString();
	}
}
