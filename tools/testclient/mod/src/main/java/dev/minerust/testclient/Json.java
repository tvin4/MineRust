package dev.minerust.testclient;

import com.google.gson.JsonObject;

/** Small JSON argument helpers with uniform error messages. */
final class Json {
	private Json() {
	}

	/** Reads a required string member or throws a readable error. */
	static String requireString(JsonObject args, String name, String hint) {
		if (!args.has(name) || !args.get(name).isJsonPrimitive()) {
			throw new IllegalArgumentException("missing \"" + name + "\" (" + hint + ")");
		}
		return args.get(name).getAsString();
	}

	/** Reads a required number member or throws a readable error. */
	static double requireDouble(JsonObject args, String name, String hint) {
		if (!args.has(name) || !args.get(name).isJsonPrimitive() || !args.get(name).getAsJsonPrimitive().isNumber()) {
			throw new IllegalArgumentException("missing number \"" + name + "\" (" + hint + ")");
		}
		return args.get(name).getAsDouble();
	}

	/** Reads a required integer member or throws a readable error. */
	static int requireInt(JsonObject args, String name, String hint) {
		return (int) Math.round(requireDouble(args, name, hint));
	}

	/** Reads an optional number member with a default. */
	static long optLong(JsonObject args, String name, long fallback) {
		return args.has(name) && args.get(name).isJsonPrimitive() && args.get(name).getAsJsonPrimitive().isNumber()
				? args.get(name).getAsLong()
				: fallback;
	}

	/** Reads an optional number member as a double. */
	static double optDouble(JsonObject args, String name, double fallback) {
		return args.has(name) && args.get(name).isJsonPrimitive() && args.get(name).getAsJsonPrimitive().isNumber()
				? args.get(name).getAsDouble()
				: fallback;
	}

	/** Reads an optional boolean member with a default. */
	static boolean optBool(JsonObject args, String name, boolean fallback) {
		return args.has(name) && args.get(name).isJsonPrimitive()
				? args.get(name).getAsBoolean()
				: fallback;
	}

	/** Reads an optional string member with a default. */
	static String optString(JsonObject args, String name, String fallback) {
		return args.has(name) && args.get(name).isJsonPrimitive()
				? args.get(name).getAsString()
				: fallback;
	}
}
