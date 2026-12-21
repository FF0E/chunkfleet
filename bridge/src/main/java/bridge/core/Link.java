package bridge.core;

import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.WebSocket;
import java.time.Duration;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionStage;
import java.util.concurrent.Executors;
import java.util.concurrent.ScheduledExecutorService;
import java.util.concurrent.ThreadLocalRandom;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

/**
 * The bridge's one WebSocket to the core, at the same address its node uses, signed in with a token that belongs
 * to this one instance. When the connection breaks, it waits a random and growing time before it tries again,
 * so that bridges do not all return in the same second after an outage.
 */
public final class Link implements WebSocket.Listener {
    private static final long MAX_WAIT_MS = 60_000;

    private final Settings settings;
    private final Log log;
    private final Consumer<Object> onMessage;
    private final Runnable onConnect;
    private final HttpClient http = HttpClient.newBuilder().connectTimeout(Duration.ofSeconds(10)).build();
    private final ScheduledExecutorService timer = Executors.newSingleThreadScheduledExecutor(r -> {
        Thread t = new Thread(r, "bridge-link");
        t.setDaemon(true);
        return t;
    });
    private final StringBuilder partial = new StringBuilder();
    private volatile WebSocket socket;
    private volatile boolean stopped;
    private int fails;
    private CompletableFuture<?> sending = CompletableFuture.completedFuture(null);

    /** Where the link writes: the platform's own logger. */
    public interface Log {
        void info(String message);

        void warn(String message);
    }

    public Link(Settings settings, Log log, Consumer<Object> onMessage, Runnable onConnect) {
        this.settings = settings;
        this.log = log;
        this.onMessage = onMessage;
        this.onConnect = onConnect;
    }

    public void start() {
        timer.execute(this::connect);
    }

    public boolean connected() {
        return socket != null;
    }

    /** Sends one message if connected; messages while disconnected are dropped, since every report repeats. */
    public synchronized void send(Object message) {
        WebSocket ws = socket;
        if (ws == null) {
            return;
        }
        String text = Json.encode(message);
        // One message at a time: Java's WebSocket refuses a send while another is in flight.
        sending = sending.handle((r, e) -> null).thenCompose(x -> ws.sendText(text, true)).exceptionally(e -> null);
    }

    /** Sends a last message and closes, waiting a few seconds at most. */
    public void stop(Object last) {
        if (last != null) {
            send(last);
        }
        stopped = true;
        WebSocket ws = socket;
        if (ws != null) {
            try {
                sending.get(3, TimeUnit.SECONDS);
                ws.sendClose(WebSocket.NORMAL_CLOSURE, "bye").get(3, TimeUnit.SECONDS);
            } catch (Exception ignored) {
                // the core will see the connection drop
            }
        }
        timer.shutdownNow();
    }

    private void connect() {
        if (stopped) {
            return;
        }
        http.newWebSocketBuilder()
            .header("Authorization", "Bearer " + settings.token())
            .connectTimeout(Duration.ofSeconds(10))
            .buildAsync(settings.bridgeUri(), this)
            .whenComplete((ws, error) -> {
                if (error != null) {
                    retry("cannot reach the core at " + settings.bridgeUri() + ": " + rootMessage(error));
                }
            });
    }

    private void retry(String why) {
        socket = null;
        if (stopped) {
            return;
        }
        fails++;
        long span = Math.min(1000L << Math.min(fails - 1, 10), MAX_WAIT_MS);
        long wait = span / 2 + ThreadLocalRandom.current().nextLong(span / 2 + 1);
        if (fails == 1) {
            log.warn(why + "; trying again, the server carries on");
        }
        timer.schedule(this::connect, wait, TimeUnit.MILLISECONDS);
    }

    @Override
    public void onOpen(WebSocket ws) {
        socket = ws;
        if (fails > 0) {
            log.info("connected to the core again");
        }
        fails = 0;
        ws.request(1);
        try {
            onConnect.run();
        } catch (RuntimeException e) {
            log.warn("error after connecting: " + e);
        }
    }

    @Override
    public CompletionStage<?> onText(WebSocket ws, CharSequence data, boolean last) {
        partial.append(data);
        if (last) {
            String text = partial.toString();
            partial.setLength(0);
            try {
                onMessage.accept(Json.decode(text));
            } catch (RuntimeException e) {
                log.warn("cannot handle a message from the core: " + e);
            }
        }
        ws.request(1);
        return null;
    }

    @Override
    public CompletionStage<?> onClose(WebSocket ws, int status, String reason) {
        retry("the core closed the connection (" + status + (reason.isEmpty() ? "" : ", " + reason) + ")");
        return null;
    }

    @Override
    public void onError(WebSocket ws, Throwable error) {
        retry("the connection to the core failed: " + rootMessage(error));
    }

    private static String rootMessage(Throwable e) {
        while (e.getCause() != null) {
            e = e.getCause();
        }
        return e.getMessage() == null ? e.toString() : e.getMessage();
    }

    /** What the agent passes in the environment. */
    public record Settings(URI bridgeUri, String token, java.util.UUID instance, String gameMode, int slots, String network) {
        /** Null when the server was started without the agent, as in a test. */
        public static Settings fromEnvironment() {
            String core = System.getenv("BRIDGE_CORE_URL");
            String token = System.getenv("BRIDGE_TOKEN");
            String instance = System.getenv("BRIDGE_INSTANCE");
            if (core == null || token == null || instance == null) {
                return null;
            }
            String ws = core.replaceFirst("^https://", "wss://").replaceFirst("^http://", "ws://").replaceAll("/+$", "");
            return new Settings(URI.create(ws + "/api/bridge"), token, java.util.UUID.fromString(instance),
                System.getenv().getOrDefault("BRIDGE_GAME_MODE", ""),
                Integer.parseInt(System.getenv().getOrDefault("BRIDGE_SLOTS", "0")),
                System.getenv().getOrDefault("BRIDGE_NETWORK", "network"));
        }
    }
}
