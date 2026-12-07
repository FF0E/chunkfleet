package io.github.ff0e.chunkfleet.base;

import io.github.ff0e.chunkfleet.base.core.Agent;
import java.time.Duration;
import java.util.Map;
import org.bukkit.event.EventHandler;
import org.bukkit.event.Listener;
import org.bukkit.event.player.PlayerJoinEvent;
import org.bukkit.event.player.PlayerQuitEvent;
import org.bukkit.event.server.ServerLoadEvent;
import org.bukkit.plugin.java.JavaPlugin;

/** Paper's side of the base: it links the server to its agent and keeps the agent told. */
public final class BasePlugin extends JavaPlugin implements Listener, Agent.Handler {
    private Base base;
    private Agent agent;

    @Override
    public void onEnable() {
        base = new Base(this);
        getServer().getMessenger().registerOutgoingPluginChannel(this, Base.CHANNEL);
        agent = Agent.fromEnvironment(this, getLogger());
        if (agent == null) {
            getLogger().info("No agent in the environment (AGENT_URL and AGENT_TOKEN), so the server runs without the panel.");
            return;
        }
        base.link(agent);
        getServer().getPluginManager().registerEvents(this, this);
        agent.start();
        // The first answer comes at once, so the plugins that depend on Base find the settings when they start.
        try {
            if (!agent.awaitFirstAnswer(Duration.ofSeconds(5))) {
                getLogger().warning("The agent has not answered within 5 s; the settings follow once it does.");
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        base.applyLimit();
        getServer().getScheduler().runTaskTimer(this, () -> base.report(true), 200, 200);
    }

    @Override
    public void onDisable() {
        if (agent != null) {
            agent.stop();
        }
    }

    @Override
    public void settings(Map<String, String> settings) {
        base.settingsChanged(settings);
    }

    @Override
    public void console(String line) {
        getServer().getScheduler().runTask(this, () -> getServer().dispatchCommand(getServer().getConsoleSender(), line));
    }

    @Override
    public void drain() {
        getServer().getScheduler().runTask(this, base::drain);
    }

    @EventHandler
    public void onLoad(ServerLoadEvent event) {
        base.ready();
    }

    @EventHandler
    public void onJoin(PlayerJoinEvent event) {
        base.joined(event.getPlayer());
        reportNextTick();
    }

    @EventHandler
    public void onQuit(PlayerQuitEvent event) {
        reportNextTick();
    }

    // A player who leaves still counts during the event, so the status waits a tick.
    private void reportNextTick() {
        getServer().getScheduler().runTask(this, () -> base.report(false));
    }
}
