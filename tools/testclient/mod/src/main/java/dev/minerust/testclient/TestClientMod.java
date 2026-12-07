package dev.minerust.testclient;

import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.minecraft.client.Minecraft;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Client entrypoint of the MineRust test-client mod (step 9, stage B).
 *
 * <p>Stage B2 starts the JSON control socket (127.0.0.1 only, one command
 * per line) and pumps its commands on the client tick. The input-path
 * commands (look/key, which must produce serverbound player_input/punch,
 * protocol ids 43/46 per reports/packets.json) arrive in stage B3.
 */
public class TestClientMod implements ClientModInitializer {
	/** Mod logger, same logging pipeline as the game itself. */
	public static final Logger LOGGER = LoggerFactory.getLogger("testclient");

	/** Default control port; override with {@code -Dtestclient.port=<port>}. */
	static final int DEFAULT_PORT = 25571;

	@Override
	public void onInitializeClient() {
		CommandDispatcher dispatcher = new CommandDispatcher();
		Minecraft minecraft = Minecraft.getInstance();
		TickQueue ticks = new TickQueue();
		InputCommands input = new InputCommands(minecraft, ticks);
		input.register(dispatcher);
		new ObserveCommand(minecraft).register(dispatcher);
		new SessionCommands(minecraft, ticks).register(dispatcher);
		// Шаг 24.0a: the creative-menu item-add path (set_creative_mode_slot).
		new CreativeCommand(minecraft).register(dispatcher);
		new TeleportCommand(minecraft).register(dispatcher);
		new ShapeReportCommand(minecraft).register(dispatcher);
		new HardnessReportCommand(minecraft).register(dispatcher);
		new ItemReportCommand(minecraft).register(dispatcher);
		new LightCommand(minecraft).register(dispatcher);
		new LightPropsCommand(minecraft).register(dispatcher);
		// Шаг 38b: the client's world clock (S29).
		new TimeCommand(minecraft).register(dispatcher);
		// Шаг 40a: inventory clicks, item use/drop and survival snapshots.
		new InventoryCommands(minecraft, ticks).register(dispatcher);
		new SurvivalReadCommands(minecraft).register(dispatcher);
		// Шаг 17b: diagnostic-only manual start/stop dig (never used by
		// scenarios); measures when the vanilla server accepts a finish.
		new DigPacketCommand(minecraft, ticks).register(dispatcher);
		int port = Integer.getInteger("testclient.port", DEFAULT_PORT);
		new ControlServer(port, dispatcher).start();
		ClientTickEvents.END_CLIENT_TICK.register(client -> {
			ticks.tick();
			dispatcher.tick();
		});
		LOGGER.info("testclient mod loaded (stage B4: session commands)");
	}
}
