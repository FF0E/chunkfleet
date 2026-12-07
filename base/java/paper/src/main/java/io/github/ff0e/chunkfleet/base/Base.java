package io.github.ff0e.chunkfleet.base;

import com.google.common.io.ByteArrayDataOutput;
import com.google.common.io.ByteStreams;
import io.github.ff0e.chunkfleet.base.core.Agent;
import io.github.ff0e.chunkfleet.base.core.Status;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.function.Consumer;
import org.bukkit.Bukkit;
import org.bukkit.entity.Player;
import org.bukkit.plugin.Plugin;

/**
 * The base's API for our own plugins on Paper and Purpur: the server's settings, live from the panel; what the server
 * reports as its status; and sending players to other servers through Velocity. A plugin that uses it declares
 * {@code depend: [Base]} in its plugin.yml, and calls it on the main thread.
 */
public final class Base {
    /** Velocity's channel for BungeeCord's plugin messages, on which Connect moves a player. */
    static final String CHANNEL = "BungeeCord";
    /** Where a drain sends the players: the lobby's server name in Velocity. */
    static final String LOBBY = "lobby";

    private static Base instance;

    private final Plugin plugin;
    private final List<Consumer<Map<String, String>>> listeners = new CopyOnWriteArrayList<>();
    private volatile Map<String, String> settings = Map.of();
    private Agent agent; // null for a server started without the panel
    // The main thread's own.
    private boolean ready;
    private boolean joinable = true;
    private boolean draining;
    private String phase;
    private Status last;

    Base(Plugin plugin) {
        this.plugin = plugin;
        instance = this;
    }

    /** The base, for a plugin that depends on Base. */
    public static Base get() {
        return instance;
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

    void link(Agent agent) {
        this.agent = agent;
    }

    /** New settings from the watch's thread, for the main thread. */
    void settingsChanged(Map<String, String> settings) {
        this.settings = settings;
        Bukkit.getScheduler().runTask(plugin, () -> {
            applyLimit();
            listeners.forEach(listener -> listener.accept(settings));
            report(false);
        });
    }

    /**
     * Sets the player limit from the setting max-players, when the component has one, so a blueprint that declares it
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

    /** The agent stops the server soon: no one new, and everyone to the lobby. */
    void drain() {
        draining = true;
        Bukkit.getOnlinePlayers().forEach(player -> send(player, LOBBY));
        report(false);
    }

    void ready() {
        ready = true;
        report(true);
    }

    void joined(Player player) {
        if (draining) {
            send(player, LOBBY);
        }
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
