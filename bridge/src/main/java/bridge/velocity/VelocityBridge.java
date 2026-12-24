package bridge.velocity;

import bridge.core.Json;
import bridge.core.Link;
import bridge.core.Messages;
import bridge.core.Messages.LiveInstance;
import bridge.core.Messages.ModuleEntry;
import bridge.core.Messages.ProblemKind;
import bridge.core.Messages.Registry;
import bridge.velocity.Routing.Candidate;
import com.google.inject.Inject;
import com.velocitypowered.api.command.CommandManager;
import com.velocitypowered.api.command.SimpleCommand;
import com.velocitypowered.api.event.Subscribe;
import com.velocitypowered.api.event.connection.DisconnectEvent;
import com.velocitypowered.api.event.connection.PluginMessageEvent;
import com.velocitypowered.api.event.player.KickedFromServerEvent;
import com.velocitypowered.api.event.player.PlayerChooseInitialServerEvent;
import com.velocitypowered.api.event.player.ServerConnectedEvent;
import com.velocitypowered.api.event.player.ServerPostConnectEvent;
import com.velocitypowered.api.event.player.ServerPreConnectEvent;
import com.velocitypowered.api.event.proxy.ListenerBoundEvent;
import com.velocitypowered.api.event.proxy.ProxyInitializeEvent;
import com.velocitypowered.api.event.proxy.ProxyShutdownEvent;
import com.velocitypowered.api.network.ListenerType;
import com.velocitypowered.api.plugin.annotation.DataDirectory;
import com.velocitypowered.api.proxy.ConnectionRequestBuilder;
import com.velocitypowered.api.proxy.Player;
import com.velocitypowered.api.proxy.ProxyServer;
import com.velocitypowered.api.proxy.messages.MinecraftChannelIdentifier;
import com.velocitypowered.api.proxy.server.RegisteredServer;
import com.velocitypowered.api.proxy.server.ServerInfo;
import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.stream.Collectors;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.format.NamedTextColor;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;
import org.slf4j.Logger;

/**
 * The bridge in Velocity. It keeps Velocity's servers in step with the core's registry: every module is a server
 * name of its own, and so is every live instance, under its UUID. A player sent to a module's name goes to the
 * fullest instance of that module that is ready, accepts players and has room. Players join in a lobby, /lobby takes
 * them back, and so does a kick or the end of the server they are on. None of this waits for the core: the bridge
 * decides from its own copy of the registry, which it keeps on disk and loads before Velocity opens its port. It
 * tells the core who is online and where, and moves, messages and kicks players for the panel.
 *
 * <p>Lifted from the earlier project's ProxyPlugin (update, onPreConnect, pick, onKicked) and VelocityBase (failed,
 * recovered, the ten second check), without waiting for a server to start, and with a readiness ping for servers
 * without a bridge, the registry on disk and a block on connecting straight to an instance.
 */
public final class VelocityBridge {
    /** A module's own server name never gets a connection, since routing replaces it with an instance. */
    private static final InetSocketAddress NOWHERE = new InetSocketAddress(InetAddress.getLoopbackAddress(), 0);
    private static final long SENT_FOR_MS = 15_000;

    private final ProxyServer proxy;
    private final Logger log;
    private final Path registryFile;
    private final Link.Settings settings = Link.Settings.fromEnvironment();
    private Link link;
    private MinecraftChannelIdentifier menuChannel;
    private volatile Registry registry = Registry.empty();
    /** The registry's instances by their server names: every join, move and report looks up where players are. */
    private volatile Map<String, LiveInstance> byName = Map.of();
    private volatile boolean bound;
    /** Instances that answered the last status request. */
    private final Set<UUID> answering = ConcurrentHashMap.newKeySet();
    /** Players the bridge has sent and who have not arrived yet: they count already, and only they may enter an instance by its name. */
    private final Map<UUID, Sent> sent = new ConcurrentHashMap<>();
    /** Someone joined, moved or left since the core last heard who is online. */
    private final AtomicBoolean moved = new AtomicBoolean();
    /** Problems reported to the core and not yet cleared. */
    private final Map<UUID, Messages.Problem> problems = new ConcurrentHashMap<>();

    private record Sent(UUID instance, long at) {}

    @Inject
    public VelocityBridge(ProxyServer proxy, Logger log, @DataDirectory Path dataDirectory) {
        this.proxy = proxy;
        this.log = log;
        this.registryFile = dataDirectory.resolve("registry.json");
    }

    @Subscribe
    public void onInitialize(ProxyInitializeEvent event) {
        String network = settings != null ? settings.network() : Optional.ofNullable(System.getenv("BRIDGE_NETWORK")).orElse("network");
        menuChannel = MinecraftChannelIdentifier.from(network + ":menu");
        proxy.getChannelRegistrar().register(menuChannel);
        // The saved registry first, so players can be placed right after a restart, before the core answers.
        loadSaved().ifPresent(saved -> {
            log.info("Loaded the saved registry: {} instances of {} modules", saved.instances().size(), saved.modules().size());
            apply(saved, true);
        });
        CommandManager commands = proxy.getCommandManager();
        commands.register(commands.metaBuilder("lobby").aliases("hub").plugin(this).build(), (SimpleCommand) invocation -> {
            if (invocation.source() instanceof Player player) {
                lobby(player, null).ifPresentOrElse(lobby -> send(player, lobby), () -> player.sendMessage(noRoom(registry.lobby())));
            }
        });
        proxy.getScheduler().buildTask(this, this::everyFiveSeconds).repeat(5, TimeUnit.SECONDS).schedule();
        proxy.getScheduler().buildTask(this, () -> {
            if (moved.getAndSet(false)) {
                reportOnline();
            }
        }).repeat(1, TimeUnit.SECONDS).schedule();
        if (settings == null) {
            log.warn("No BRIDGE_* settings in the environment: running from the saved registry alone, without the core");
            return;
        }
        link = new Link(settings, new Link.Log() {
            @Override
            public void info(String message) {
                log.info(message);
            }

            @Override
            public void warn(String message) {
                log.warn(message);
            }
        }, this::onMessage, this::onConnect);
        link.start();
    }

    @Subscribe
    public void onBound(ListenerBoundEvent event) {
        if (event.getListenerType() == ListenerType.MINECRAFT) {
            bound = true;
            reportState();
        }
    }

    @Subscribe
    public void onShutdown(ProxyShutdownEvent event) {
        if (link != null) {
            link.stop(new Messages.Goodbye());
        }
    }

    // ------------------------------------------------------------------ the link to the core

    private void onConnect() {
        link.send(new Messages.Hello(Messages.PROTOCOL, settings.instance(), version(), settings.module(), settings.slots()));
        reportState();
        reportOnline();
        // Notices are worked out from the current state, so a core that restarted hears every open problem again.
        problems.values().forEach(link::send);
    }

    private void onMessage(Object message) {
        if (message instanceof Registry next) {
            apply(next, false);
        } else if (message instanceof Messages.Command command) {
            proxy.getCommandManager().executeAsync(proxy.getConsoleCommandSource(), command.line()).whenComplete((ok, error) ->
                link.send(new Messages.Result(command.id(), error == null && Boolean.TRUE.equals(ok), error == null ? "" : String.valueOf(error.getMessage()))));
        } else if (message instanceof Messages.Act act) {
            act(act);
        }
    }

    private void reportState() {
        if (link != null) {
            link.send(new Messages.State(bound ? Messages.ServerState.READY : Messages.ServerState.STARTING, true, proxy.getPlayerCount()));
        }
    }

    private void reportOnline() {
        if (link != null) {
            link.send(new Messages.Online(proxy.getAllPlayers().stream()
                .map(p -> new Messages.OnlinePlayer(p.getUniqueId(), p.getUsername(), where(p).map(LiveInstance::id).orElse(null)))
                .toList()));
        }
    }

    // ------------------------------------------------------------------ what the panel does to players

    /** Does it to every player named and answers with what went wrong, if anything did. */
    private void act(Messages.Act act) {
        Component text = Component.text(act.text() == null ? "" : act.text());
        List<CompletableFuture<String>> all;
        if (act.action() == Messages.Action.MESSAGE && act.players().isEmpty()) {
            proxy.getAllPlayers().stream()
                .filter(p -> act.to() == null || where(p).filter(i -> i.id().equals(act.to())).isPresent())
                .forEach(p -> p.sendMessage(text));
            all = List.of();
        } else {
            all = act.players().stream().map(id -> proxy.getPlayer(id).map(p -> act(act, p, text))
                .orElseGet(() -> CompletableFuture.completedFuture("a player left in the meantime"))).toList();
        }
        CompletableFuture.allOf(all.toArray(CompletableFuture[]::new)).whenComplete((r, e) -> {
            String wrong = all.stream().map(f -> f.exceptionally(x -> String.valueOf(rootMessage(x))).join())
                .filter(s -> !s.isEmpty()).distinct().reduce((a, b) -> a + "; " + b).orElse("");
            link.send(new Messages.Result(act.id(), wrong.isEmpty(), wrong));
        });
    }

    /** Empty when it worked, else why it did not. */
    private CompletableFuture<String> act(Messages.Act act, Player player, Component text) {
        switch (act.action()) {
            case MESSAGE -> player.sendMessage(text);
            case KICK -> player.disconnect(act.text() == null || act.text().isBlank() ? Component.text("You were kicked from the network.") : text);
            case LOBBY -> {
                if (where(player).filter(i -> i.module().equals(registry.lobby())).isPresent()) {
                    return CompletableFuture.completedFuture(player.getUsername() + " is in the lobby already");
                }
                return lobby(player, null).map(to -> move(player, to))
                    .orElseGet(() -> CompletableFuture.completedFuture("no lobby has room for " + player.getUsername()));
            }
            case MOVE -> {
                return Optional.ofNullable(act.to()).flatMap(id -> proxy.getServer(id.toString())).map(to -> move(player, to))
                    .orElseGet(() -> CompletableFuture.completedFuture("that server does not run"));
            }
        }
        return CompletableFuture.completedFuture("");
    }

    /**
     * Moves a player to one server because the owner says so, whether or not it takes new players right now. The
     * server has the last word, and a refusal comes back with its reason instead of sending the player elsewhere.
     */
    private CompletableFuture<String> move(Player player, RegisteredServer to) {
        String name = player.getUsername();
        instance(to.getServerInfo().getName()).ifPresent(i -> sent.put(player.getUniqueId(), new Sent(i.id(), System.currentTimeMillis())));
        return player.createConnectionRequest(to).connect().handle((result, error) -> {
            if (error == null && result.isSuccessful()) {
                return "";
            }
            sent.remove(player.getUniqueId());
            if (error != null) {
                return name + " could not connect: " + rootMessage(error);
            }
            return name + switch (result.getStatus()) {
                case ConnectionRequestBuilder.Status.ALREADY_CONNECTED -> " is there already";
                case ConnectionRequestBuilder.Status.CONNECTION_IN_PROGRESS -> " is on the way to another server";
                default -> " was refused: " + result.getReasonComponent().map(PlainTextComponentSerializer.plainText()::serialize).orElse("the server gave no reason");
            };
        });
    }

    private static String rootMessage(Throwable e) {
        while (e.getCause() != null) {
            e = e.getCause();
        }
        return e.getMessage() == null ? e.toString() : e.getMessage();
    }

    // ------------------------------------------------------------------ the registry

    /**
     * Velocity's servers become the registry's modules and instances. A player on an instance that leaves the
     * registry stays there until it ends. Until the core's list has settled after a restart, nothing is removed.
     */
    private synchronized void apply(Registry next, boolean fromDisk) {
        Map<String, ServerInfo> wanted = new HashMap<>();
        for (ModuleEntry module : next.modules()) {
            wanted.put(module.name(), new ServerInfo(module.name(), NOWHERE));
        }
        for (LiveInstance instance : next.instances()) {
            wanted.put(instance.id().toString(), new ServerInfo(instance.id().toString(), address(instance.address())));
        }
        if (next.settled() || fromDisk) {
            for (RegisteredServer server : proxy.getAllServers()) {
                ServerInfo info = server.getServerInfo();
                if (!info.equals(wanted.get(info.getName()))) {
                    proxy.unregisterServer(info);
                }
            }
        }
        for (ServerInfo info : wanted.values()) {
            Optional<RegisteredServer> have = proxy.getServer(info.getName());
            if (have.isPresent() && !have.get().getServerInfo().equals(info)) {
                proxy.unregisterServer(have.get().getServerInfo());
            }
            if (proxy.getServer(info.getName()).isEmpty()) {
                proxy.registerServer(info);
            }
        }
        Registry merged = next;
        if (!next.settled() && !fromDisk) {
            // Keep what the old copy knew that the unsettled list does not, so silence is not a stop.
            Map<UUID, LiveInstance> all = new HashMap<>();
            registry.instances().forEach(i -> all.put(i.id(), i));
            next.instances().forEach(i -> all.put(i.id(), i));
            merged = new Registry(next.version(), false, next.lobby() != null ? next.lobby() : registry.lobby(), next.modules().isEmpty() ? registry.modules() : next.modules(), List.copyOf(all.values()));
        }
        registry = merged;
        byName = merged.instances().stream().collect(Collectors.toMap(i -> i.id().toString(), i -> i, (a, b) -> b));
        if (!fromDisk) {
            save(next.settled() ? next : merged);
        }
        pingAll();
        sendMenus();
    }

    private Optional<Registry> loadSaved() {
        try {
            if (Files.exists(registryFile)) {
                return Optional.of(Json.GSON.fromJson(Files.readString(registryFile), Registry.class));
            }
        } catch (IOException | RuntimeException e) {
            log.warn("Cannot read the saved registry {}: {}", registryFile, e.toString());
        }
        return Optional.empty();
    }

    private void save(Registry r) {
        try {
            Files.createDirectories(registryFile.getParent());
            Path tmp = registryFile.resolveSibling("registry.json.tmp");
            Files.writeString(tmp, Json.GSON.toJson(r));
            Files.move(tmp, registryFile, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
        } catch (IOException e) {
            log.warn("Cannot save the registry: {}", e.toString());
        }
    }

    /** host:port as Velocity reads a server's address: an IP address as it is, a host name unresolved. */
    private static InetSocketAddress address(String address) {
        URI uri = URI.create("tcp://" + address);
        try {
            return new InetSocketAddress(InetAddress.ofLiteral(uri.getHost()), uri.getPort());
        } catch (IllegalArgumentException e) {
            return InetSocketAddress.createUnresolved(uri.getHost(), uri.getPort());
        }
    }

    private Optional<ModuleEntry> module(String name) {
        return registry.modules().stream().filter(m -> m.name().equals(name)).findFirst();
    }

    private Optional<LiveInstance> instance(String serverName) {
        return Optional.ofNullable(byName.get(serverName));
    }

    /** The instance a player is on. */
    private Optional<LiveInstance> where(Player player) {
        return player.getCurrentServer().flatMap(s -> instance(s.getServerInfo().getName()));
    }

    /** Velocity's own count of an instance's players, with those sent there who have not arrived yet. */
    private Candidate candidate(LiveInstance i) {
        int players = proxy.getServer(i.id().toString()).map(s -> s.getPlayersConnected().size()).orElse(0);
        long now = System.currentTimeMillis();
        players += (int) sent.values().stream().filter(s -> s.instance().equals(i.id()) && now - s.at() < SENT_FOR_MS).count();
        return new Candidate(i, answering.contains(i.id()), players);
    }

    private Optional<RegisteredServer> pick(String module, UUID except) {
        boolean closing = module(module).map(ModuleEntry::closing).orElse(true);
        boolean isLobby = module.equals(registry.lobby());
        List<Candidate> candidates = registry.instances().stream().filter(i -> i.module().equals(module)).map(this::candidate).toList();
        return Routing.pick(candidates, !isLobby, closing, except).flatMap(c -> proxy.getServer(c.instance().id().toString()));
    }

    /** A lobby instance for a player: another lobby when they come from one. */
    private Optional<RegisteredServer> lobby(Player player, RegisteredServer from) {
        String lobby = registry.lobby();
        if (lobby == null) {
            return Optional.empty();
        }
        UUID except = from == null ? null : instance(from.getServerInfo().getName()).map(LiveInstance::id).orElse(null);
        return pick(lobby, except);
    }

    /** Why a player cannot be sent to a module right now, under the name the lobby menu shows for it. */
    private Component noRoom(String module) {
        Optional<ModuleEntry> entry = module == null ? Optional.empty() : module(module);
        String name = entry.map(m -> m.label() == null || m.label().isBlank() ? m.name() : m.label()).orElse("The lobby");
        List<Candidate> candidates = registry.instances().stream().filter(i -> i.module().equals(module)).map(this::candidate).toList();
        boolean full = Routing.state(candidates, entry.map(ModuleEntry::closing).orElse(true)).equals("full");
        return Component.text(name + (full ? " is full right now. Try again in a moment." : " is not running right now."), NamedTextColor.RED);
    }

    private void send(Player player, RegisteredServer to) {
        instance(to.getServerInfo().getName()).ifPresent(i -> sent.put(player.getUniqueId(), new Sent(i.id(), System.currentTimeMillis())));
        player.createConnectionRequest(to).fireAndForget();
    }

    // ------------------------------------------------------------------ players

    /** Players join in a lobby; without one, Velocity turns them away with its message for no servers. */
    @Subscribe
    public void onChooseInitialServer(PlayerChooseInitialServerEvent event) {
        lobby(event.getPlayer(), null).ifPresent(lobby -> {
            instance(lobby.getServerInfo().getName()).ifPresent(i -> sent.put(event.getPlayer().getUniqueId(), new Sent(i.id(), System.currentTimeMillis())));
            event.setInitialServer(lobby);
        });
    }

    /**
     * A player sent to a module's name, by the lobby menu, a plugin or /server, goes to one of its instances,
     * through a request of its own. A player may not enter an instance by its name unless the bridge sent them,
     * since /server is open to everyone and would otherwise let anyone jump into any match.
     */
    @Subscribe
    public void onPreConnect(ServerPreConnectEvent event) {
        Player player = event.getPlayer();
        String name = event.getOriginalServer().getServerInfo().getName();
        if (module(name).isPresent()) {
            event.setResult(ServerPreConnectEvent.ServerResult.denied());
            pick(name, null).ifPresentOrElse(to -> send(player, to), () -> player.sendMessage(noRoom(name)));
            return;
        }
        Optional<LiveInstance> target = instance(name);
        if (target.isPresent()) {
            Sent s = sent.get(player.getUniqueId());
            if (s == null || !s.instance().equals(target.get().id()) || System.currentTimeMillis() - s.at() >= SENT_FOR_MS) {
                event.setResult(ServerPreConnectEvent.ServerResult.denied());
                player.sendMessage(Component.text("That server cannot be entered directly.", NamedTextColor.RED));
            }
        }
    }

    @Subscribe
    public void onConnected(ServerConnectedEvent event) {
        sent.remove(event.getPlayer().getUniqueId());
        instance(event.getServer().getServerInfo().getName()).ifPresent(i -> recovered(i.id(), ProblemKind.LOGIN_REFUSED));
    }

    /** A player who reached a lobby gets the menu's list over their own connection. */
    @Subscribe
    public void onPostConnect(ServerPostConnectEvent event) {
        moved.set(true);
        Player player = event.getPlayer();
        player.getCurrentServer().ifPresent(conn -> instance(conn.getServerInfo().getName())
            .filter(i -> i.module().equals(registry.lobby()))
            .ifPresent(i -> conn.sendPluginMessage(menuChannel, menuBytes())));
    }

    @Subscribe
    public void onDisconnect(DisconnectEvent event) {
        moved.set(true);
        sent.remove(event.getPlayer().getUniqueId());
    }

    /**
     * A player whose server ends or kicks them goes to a lobby, or to another lobby when it was a lobby. A join an
     * instance refused, as when its match had just started, tries the next instance of the module, since the instance
     * has the last word. A kick without a reason is a connection that failed; one with a reason from a server the
     * player was not on yet is a refused login, such as for a wrong forwarding secret.
     */
    @Subscribe
    public void onKicked(KickedFromServerEvent event) {
        Player player = event.getPlayer();
        RegisteredServer server = event.getServer();
        Optional<LiveInstance> inst = instance(server.getServerInfo().getName());
        sent.remove(player.getUniqueId());
        if (inst.isPresent() && event.kickedDuringServerConnect()) {
            if (event.getServerKickReason().isEmpty()) {
                unreachable(server, inst.get().id());
            } else {
                problem(new Messages.Problem(inst.get().id(), ProblemKind.LOGIN_REFUSED,
                    PlainTextComponentSerializer.plainText().serialize(event.getServerKickReason().get())));
            }
            Optional<RegisteredServer> next = pick(inst.get().module(), inst.get().id());
            if (next.isEmpty() && player.getCurrentServer().isEmpty()) {
                next = lobby(player, server);
            }
            next.ifPresent(to -> {
                instance(to.getServerInfo().getName()).ifPresent(i -> sent.put(player.getUniqueId(), new Sent(i.id(), System.currentTimeMillis())));
                event.setResult(KickedFromServerEvent.RedirectPlayer.create(to));
            });
            return;
        }
        if (!event.kickedDuringServerConnect()) {
            lobby(player, server).ifPresent(lobby -> {
                instance(lobby.getServerInfo().getName()).ifPresent(i -> sent.put(player.getUniqueId(), new Sent(i.id(), System.currentTimeMillis())));
                event.setResult(KickedFromServerEvent.RedirectPlayer.create(lobby));
            });
        }
    }

    /** The menu's channel carries Velocity's list to the lobby only: a client may not forge it. */
    @Subscribe
    public void onPluginMessage(PluginMessageEvent event) {
        if (event.getIdentifier().equals(menuChannel)) {
            event.setResult(PluginMessageEvent.ForwardResult.handled());
        }
    }

    // ------------------------------------------------------------------ the lobby menu

    private byte[] menuBytes() {
        return Json.GSON.toJson(Routing.menu(registry, this::candidate)).getBytes(StandardCharsets.UTF_8);
    }

    /** Every player standing in a lobby gets the current list, so the menu shows changes without a rejoin. */
    private void sendMenus() {
        String lobby = registry.lobby();
        if (lobby == null || menuChannel == null) {
            return;
        }
        byte[] data = menuBytes();
        for (LiveInstance i : registry.instances()) {
            if (!i.module().equals(lobby)) {
                continue;
            }
            proxy.getServer(i.id().toString()).ifPresent(server -> server.getPlayersConnected()
                .forEach(p -> p.getCurrentServer().ifPresent(conn -> conn.sendPluginMessage(menuChannel, data))));
        }
    }

    // ------------------------------------------------------------------ checks and reports

    /** Every five seconds: a sign of life to the core, a status request to every instance, and the menus. */
    private void everyFiveSeconds() {
        long now = System.currentTimeMillis();
        sent.values().removeIf(s -> now - s.at() >= SENT_FOR_MS);
        pingAll();
        reportState();
        sendMenus();
    }

    /**
     * A status request to every instance. A server without a bridge counts as ready once it answers; one that stops
     * answering is reported, and the report clears itself once it answers again or leaves the registry.
     */
    private void pingAll() {
        for (LiveInstance i : registry.instances()) {
            proxy.getServer(i.id().toString()).ifPresent(server -> server.ping().whenComplete((ping, error) -> {
                if (error == null) {
                    answering.add(i.id());
                    recovered(i.id(), ProblemKind.UNREACHABLE);
                } else {
                    boolean was = answering.remove(i.id());
                    if (was || i.state() == Messages.LiveState.READY) {
                        unreachable(server, i.id());
                    }
                }
            }));
        }
        Set<UUID> live = new java.util.HashSet<>();
        registry.instances().forEach(i -> live.add(i.id()));
        answering.retainAll(live);
        problems.keySet().stream().filter(id -> !live.contains(id)).toList().forEach(id -> {
            Messages.Problem p = problems.remove(id);
            if (p != null && link != null) {
                link.send(new Messages.Recovered(id, p.kind()));
            }
        });
    }

    private void unreachable(RegisteredServer server, UUID id) {
        server.ping().whenComplete((ping, error) -> {
            String reason = error == null ? "a player's connection failed, while a status request worked" : rootMessage(error);
            InetSocketAddress a = server.getServerInfo().getAddress();
            problem(new Messages.Problem(id, ProblemKind.UNREACHABLE, a.getHostString() + ":" + a.getPort() + ": " + reason));
        });
    }

    private void problem(Messages.Problem p) {
        Messages.Problem old = problems.put(p.server(), p);
        if (link != null && (old == null || !old.equals(p))) {
            link.send(p);
        }
    }

    private void recovered(UUID id, ProblemKind kind) {
        Messages.Problem p = problems.get(id);
        if (p != null && p.kind() == kind && problems.remove(id, p) && link != null) {
            link.send(new Messages.Recovered(id, kind));
        }
    }

    private String version() {
        return Optional.ofNullable(getClass().getPackage().getImplementationVersion()).orElse("0.1.0");
    }
}
