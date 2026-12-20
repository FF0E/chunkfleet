package io.github.ff0e.chunkfleet.base;

import com.google.common.io.ByteArrayDataOutput;
import com.google.common.io.ByteStreams;
import io.github.ff0e.chunkfleet.base.core.Agent;
import io.github.ff0e.chunkfleet.base.core.Status;
import java.time.Duration;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.function.Consumer;
import org.bukkit.Bukkit;
import org.bukkit.entity.Player;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.plugin.java.JavaPlugin;

/**
 * The base on Paper and Purpur, compiled into a module's own plugin: it links the server to its agent for its status,
 * live settings, console lines from the panel and moving players out before a stop, and gives the plugin the server's
 * settings, what the server reports, and sending players to other servers through Velocity. The plugin starts it in
 * its onEnable and stops it in its onDisable, and calls it on the main thread. Only the module's own plugin starts
 * it, so a server keeps one link to its agent.
 */
public final class Base implements Agent.Handler, Listener {
    /** Velocity's channel for BungeeCord's plugin messages, on which Connect moves a player. */
    static final String CHANNEL = "BungeeCord";
    /** Where a drain sends the players: the server name that stands for every lobby in Velocity. */
    static final String LOBBY = "lobby";

    private final JavaPlugin plugin;
    private final List<Consumer<Map<String, String>>> listeners = new CopyOnWriteArrayList<>();
    private volatile Map<String, String> settings = Map.of();
    private Agent agent; // null for a server started without the panel
    // The main thread's own.
    private boolean ready;
    private boolean joinable = true;
    private boolean draining;
    private String phase;
    private Status last;

    private Base(JavaPlugin plugin) {
        this.plugin = plugin;
    }

    /**
     * Starts the base for the plugin, from its onEnable. It waits up to 5 s for the agent's first answer, which comes
     * at once, so the plugin finds the settings right after. A server started without an agent, as outside the panel,
     * runs without it, with no settings.
     */
    public static Base start(JavaPlugin plugin) {
        Base base = new Base(plugin);
        plugin.getServer().getMessenger().registerOutgoingPluginChannel(plugin, CHANNEL);
        base.agent = Agent.fromEnvironment(base, plugin.getLogger());
        if (base.agent == null) {
            plugin.getLogger().info("No agent in the environment (AGENT_URL and AGENT_TOKEN), so the server runs without the panel.");
            return base;
        }
        plugin.getServer().getPluginManager().registerEvents(base, plugin);
        base.agent.start();
        try {
            if (!base.agent.awaitFirstAnswer(Duration.ofSeconds(5))) {
                plugin.getLogger().warning("The agent has not answered within 5 s; the settings follow once it does.");
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        base.applyLimit();
        plugin.getServer().getScheduler().runTaskTimer(plugin, () -> base.report(true), 200, 200);
        return base;
    }

    /** Stops the base, from the plugin's onDisable. */
    public void stop() {
        if (agent != null) {
            agent.stop();
        }
    }

    /**
     * Every setting of the server's component as the panel holds it now, or none for a server started without the
     * panel. Secrets are in clear, so never log them.
     */
    public Map<String, String> settings() {
        return settings;
    }

    /** Calls the listener on the main thread with all settings whenever one of them changes. */
    public void onSettings(Consumer<Map<String, String>> listener) {
        listeners.add(listener);
    }

    /** Whether the server takes players now, by the plugin's rules, true at first. A full or draining server never does. */
    public void joinable(boolean joinable) {
        this.joinable = joinable;
        report(false);
    }

    /** Free text for the panel's instances page, such as "waiting" or "in game"; null for none. */
    public void phase(String phase) {
        this.phase = phase;
        report(false);
    }

    /**
     * Says the round is over: the phase becomes "done", and the server takes no one new. The panel then deletes an
     * instance of a mode on demand, once the drain has moved its players to the lobby.
     */
    public void done() {
        phase = "done";
        joinable(false);
    }

    /** Sends the player to another server by its name in Velocity, such as "lobby" or a mode's component. */
    public void send(Player player, String server) {
        ByteArrayDataOutput out = ByteStreams.newDataOutput();
        out.writeUTF("Connect");
        out.writeUTF(server);
        player.sendPluginMessage(plugin, CHANNEL, out.toByteArray());
    }

    /** New settings from the watch's thread, for the main thread. */
    @Override
    public void settings(Map<String, String> settings) {
        this.settings = settings;
        Bukkit.getScheduler().runTask(plugin, () -> {
            applyLimit();
            listeners.forEach(listener -> listener.accept(settings));
            report(false);
        });
    }

    /**
     * Sets the player limit from the setting max-players, when the component has one, so a module that declares it
     * changes the limit live; server.properties holds the limit only until then.
     */
    void applyLimit() {
        String max = settings.get("max-players");
        if (max == null) {
            return;
        }
        try {
            Bukkit.setMaxPlayers(Integer.parseInt(max.strip()));
        } catch (IllegalArgumentException e) { // not a number, or below 0
            plugin.getLogger().warning("The setting max-players must be a whole number of 0 or more, not " + max + ".");
        }
    }

    /** A console line from the panel, run on the main thread as a console command. */
    @Override
    public void console(String line) {
        Bukkit.getScheduler().runTask(plugin, () -> Bukkit.dispatchCommand(Bukkit.getConsoleSender(), line));
    }

    /** The agent stops the server soon: no one new, and everyone to the lobby. */
    @Override
    public void drain() {
        Bukkit.getScheduler().runTask(plugin, () -> {
            draining = true;
            Bukkit.getOnlinePlayers().forEach(player -> send(player, LOBBY));
            report(false);
        });
    }

    @EventHandler
    public void onLoad(ServerLoadEvent event) {
        ready = true;
        report(true);
    }

    @EventHandler
    public void onJoin(PlayerJoinEvent event) {
        if (draining) {
            send(event.getPlayer(), LOBBY);
        }
        reportNextTick();
    }

    @EventHandler
    public void onQuit(PlayerQuitEvent event) {
        reportNextTick();
    }

    // A player who leaves still counts during the event, so the status waits a tick.
    private void reportNextTick() {
        Bukkit.getScheduler().runTask(plugin, () -> report(false));
    }

    /**
     * Posts the status, gathered here on the main thread, so a hung main thread stops the posts and the agent reports
     * the server as not responding. It goes when it changed, or always. Nothing goes before the server is ready.
     */
    void report(boolean always) {
        if (agent == null || !ready) {
            return;
        }
        int players = Bukkit.getOnlinePlayers().size();
        Status now = new Status(true, joinable && !draining && players < Bukkit.getMaxPlayers(), players, phase);
        if (always || !now.equals(last)) {
            last = now;
            agent.status(now);
        }
    }
}
