package io.github.ff0e.chunkfleet.base.velocity;

import com.velocitypowered.api.event.Subscribe;
import com.velocitypowered.api.event.connection.DisconnectEvent;
import com.velocitypowered.api.event.connection.PostLoginEvent;
import com.velocitypowered.api.event.player.KickedFromServerEvent;
import com.velocitypowered.api.event.player.ServerConnectedEvent;
import com.velocitypowered.api.event.proxy.ListenerBoundEvent;
import com.velocitypowered.api.event.proxy.ProxyShutdownEvent;
import com.velocitypowered.api.network.ListenerType;
import com.velocitypowered.api.proxy.ProxyServer;
import com.velocitypowered.api.proxy.server.RegisteredServer;
import io.github.ff0e.chunkfleet.base.core.Agent;
import io.github.ff0e.chunkfleet.base.core.Registry;
import io.github.ff0e.chunkfleet.base.core.Status;
import java.net.InetSocketAddress;
import java.time.Duration;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.concurrent.CompletionException;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;
import java.util.logging.Logger;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;

/**
 * The base on Velocity, compiled into the proxy's own plugin: it reports Velocity's players, runs console lines from
 * the panel as Velocity console commands, hands the plugin the registry view, tells the panel about servers Velocity
 * cannot connect to, or that refuse a login, until that works again, and passes on the plugin's demand for modes. On
 * a drain it reports 0 players at once, since Velocity has nowhere to send them.
 */
public final class VelocityBase implements Agent.Handler {
    private final ProxyServer proxy;
    private final Agent agent;
    private final Consumer<Registry> registry;
    // Servers a connection failed to, which the base pings until they answer or leave the registry view, and servers
    // that refused a login, until a player's connection to them works. By name, since a server that leaves the view
    // and comes back is a new object, and instances of modes on demand come and go all the time.
    private final Set<String> unreachable = ConcurrentHashMap.newKeySet();
    private final Set<String> refused = ConcurrentHashMap.newKeySet();
    private volatile boolean ready;
    private volatile boolean draining;

    private VelocityBase(ProxyServer proxy, Logger log, Consumer<Registry> registry) {
        this.proxy = proxy;
        this.agent = Agent.fromEnvironment(this, log);
        this.registry = registry;
    }

    /**
     * Starts the base for the plugin, on its ProxyInitializeEvent, and hands the plugin each registry view. It waits
     * up to 5 s for the agent's first answer, which comes at once with the last view, since Velocity opens its port
     * only after that event: so players never meet a Velocity without servers. A proxy started without an agent, as
     * outside the panel, runs without it, and gets null.
     */
    public static VelocityBase start(ProxyServer proxy, Object plugin, Consumer<Registry> registry) {
        String id = proxy.getPluginManager().ensurePluginContainer(plugin).getDescription().getId();
        Logger log = Logger.getLogger(id);
        VelocityBase base = new VelocityBase(proxy, log, registry);
        if (base.agent == null) {
            log.info("No agent in the environment (AGENT_URL and AGENT_TOKEN), so the proxy runs without the panel.");
            return null;
        }
        proxy.getEventManager().register(plugin, base);
        proxy.getScheduler().buildTask(plugin, base::everyTenSeconds).repeat(10, TimeUnit.SECONDS).schedule();
        base.agent.start();
        try {
            if (!base.agent.awaitFirstAnswer(Duration.ofSeconds(5))) {
                log.warning("The agent did not answer within 5 s, so Velocity opens its port before it knows its servers.");
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
        return base;
    }

    /**
     * Tells the panel how many players wait for a mode that has no instance to take them, so it starts one; 0 once
     * none waits. The plugin repeats it while players wait.
     */
    public void demand(String mode, int players) {
        agent.event(Map.of("kind", "demand", "target", mode, "players", players));
    }

    @Override
    public void settings(Map<String, String> settings) {
        // Velocity's settings all reach its files at a start.
    }

    @Override
    public void registry(Registry registry) {
        this.registry.accept(registry);
    }

    @Override
    public void console(String line) {
        proxy.getCommandManager().executeAsync(proxy.getConsoleCommandSource(), line).thenAccept(found -> {
            if (!found) { // as Velocity's own console answers
                proxy.getConsoleCommandSource().sendMessage(
                    Component.translatable("velocity.command.command-does-not-exist", NamedTextColor.RED));
            }
        });
    }

    @Override
    public void drain() {
        draining = true;
        report();
    }

    @Subscribe
    public void onBound(ListenerBoundEvent event) {
        if (event.getListenerType() == ListenerType.MINECRAFT) {
            ready = true;
            report();
        }
    }

    @Subscribe
    public void onLogin(PostLoginEvent event) {
        report();
    }

    @Subscribe
    public void onDisconnect(DisconnectEvent event) {
        report();
    }

    /**
     * A kick without a reason from the server is a connection that failed, as Velocity's own handling shows. One with a
     * reason from a server the player was not on yet is a refused login, such as for a wrong forwarding secret.
     */
    @Subscribe
    public void onKicked(KickedFromServerEvent event) {
        RegisteredServer server = event.getServer();
        if (event.getServerKickReason().isEmpty()) {
            failed(server);
        } else if (event.getPlayer().getCurrentServer().map(current -> !current.getServer().equals(server)).orElse(true)) {
            refused.add(server.getServerInfo().getName());
            agent.event(Map.of("kind", "login_refused", "target", server.getServerInfo().getName(),
                "reason", PlainTextComponentSerializer.plainText().serialize(event.getServerKickReason().get())));
        }
    }

    @Subscribe
    public void onConnected(ServerConnectedEvent event) {
        recovered(refused, "login_refused", event.getServer().getServerInfo().getName());
    }

    @Subscribe
    public void onShutdown(ProxyShutdownEvent event) {
        agent.stop();
    }

    /**
     * Reports the players, and pings each server a connection failed to. One that answers, or that left the registry
     * view, as a deleted instance does, clears its notice; so does a server that refused a login and then left.
     */
    private void everyTenSeconds() {
        report();
        for (String name : unreachable) {
            Runnable cleared = () -> recovered(unreachable, "conn_failed", name);
            proxy.getServer(name).ifPresentOrElse(server -> server.ping().thenRun(cleared), cleared);
        }
        for (String name : refused) {
            if (proxy.getServer(name).isEmpty()) {
                recovered(refused, "login_refused", name);
            }
        }
    }

    private void recovered(Set<String> problems, String kind, String name) {
        if (problems.remove(name)) {
            agent.event(Map.of("kind", "recovered", "of", kind, "target", name));
        }
    }

    /** Reports a failed connection, with the error a ping of the server gives, and watches the server from then on. */
    private void failed(RegisteredServer server) {
        server.ping().whenComplete((ping, error) -> {
            String reason = "a player's connection failed, while a ping worked";
            if (error != null) {
                Throwable cause = error instanceof CompletionException && error.getCause() != null ? error.getCause() : error;
                reason = Objects.requireNonNullElse(cause.getMessage(), cause.toString());
            }
            InetSocketAddress address = server.getServerInfo().getAddress();
            unreachable.add(server.getServerInfo().getName());
            agent.event(Map.of("kind", "conn_failed", "target", server.getServerInfo().getName(),
                "address", address.getHostString() + ":" + address.getPort(), "reason", reason));
        });
    }

    private void report() {
        if (ready) {
            agent.status(new Status(true, !draining, draining ? 0 : proxy.getPlayerCount(), null));
        }
    }
}
