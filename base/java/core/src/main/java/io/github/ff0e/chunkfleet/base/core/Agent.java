package io.github.ff0e.chunkfleet.base.core;

import com.google.gson.Gson;
import java.io.IOException;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.time.Duration;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ThreadLocalRandom;
import java.util.concurrent.TimeUnit;
import java.util.logging.Logger;

/**
 * The base's link to the agent on its machine, through the agent's local API as docs/local-api.md describes
 * it: one watch at a time for settings, console lines, the drain and Velocity's registry view, and statuses and events
 * posted without waiting for their answers. Plain Java, so the bases for Paper and Velocity share it.
 */
public final class Agent {
    /** What the base does with the agent's news. Every call comes from the watch's thread, in order. */
    public interface Handler {
        /** All of the server's settings, at the first answer and after every change. Secrets are in clear: never log them. */
        void settings(Map<String, String> settings);

        /** A line the admin typed on the console page, to run as a console command. */
        void console(String line);

        /** The agent stops the server soon, so the base stops taking players and moves them out. It comes once. */
        void drain();

        /** Velocity's registry view, complete, at the first answer that carries it and after every change. */
        default void registry(Registry registry) {}
    }

    // The agent holds a watch for 15 s when nothing happens, so the base gives it 30 s after 1 s to connect.
    private static final Duration CONNECT = Duration.ofSeconds(1);
    private static final Duration WATCH = Duration.ofSeconds(30);
    private static final Duration POST = Duration.ofSeconds(5);
    private static final Gson GSON = new Gson();

    // HTTP/1.1, since the client would otherwise ask for HTTP/2 first, which the agent does not speak.
    private final HttpClient http = HttpClient.newBuilder().version(HttpClient.Version.HTTP_1_1).connectTimeout(CONNECT).build();
    private final String url;
    private final String token;
    private final Handler handler;
    private final Logger log;
    private final CountDownLatch answered = new CountDownLatch(1);
    private Thread watcher;
    // The watch thread's own.
    private Map<String, String> settings = Map.of();
    private Registry registry;
    private boolean draining;

    Agent(String url, String token, Handler handler, Logger log) {
        this.url = url;
        this.token = token;
        this.handler = handler;
        this.log = log;
    }

    /**
     * The agent named by the server's environment, AGENT_URL and AGENT_TOKEN, or null for a server started without
     * them, as outside the panel.
     */
    public static Agent fromEnvironment(Handler handler, Logger log) {
        String url = System.getenv("AGENT_URL");
        String token = System.getenv("AGENT_TOKEN");
        if (url == null || url.isEmpty() || token == null || token.isEmpty()) {
            return null;
        }
        return new Agent(url, token, handler, log);
    }

    /** Starts the watch on a thread of its own. */
    public void start() {
        watcher = Thread.ofVirtual().name("base-watch").start(this::watch);
    }

    /** Waits until the first answer is in, which the agent gives at once, so the settings are known; false after the timeout. */
    public boolean awaitFirstAnswer(Duration timeout) throws InterruptedException {
        return answered.await(timeout.toMillis(), TimeUnit.MILLISECONDS);
    }

    /** Ends the watch, as the server stops. */
    public void stop() {
        if (watcher != null) {
            watcher.interrupt();
        }
    }

    /** Posts the server's status. A lost one needs no retry, since the next follows within 10 s. */
    public void status(Status status) {
        post("/v1/status", GSON.toJson(status));
    }

    /** Posts an event, such as a kind of conn_failed with its target. A lost one is dropped, since those that matter repeat. */
    public void event(Map<String, ?> event) {
        post("/v1/events", GSON.toJson(event));
    }

    private void post(String path, String json) {
        http.sendAsync(request(path).timeout(POST).header("Content-Type", "application/json")
            .POST(HttpRequest.BodyPublishers.ofString(json)).build(), HttpResponse.BodyHandlers.discarding());
    }

    private HttpRequest.Builder request(String path) {
        return HttpRequest.newBuilder(URI.create(url + path)).header("Authorization", "Bearer " + token);
    }

    private void watch() {
        long gen = 0;
        int failures = 0;
        while (true) {
            try {
                HttpResponse<String> answer = http.send(request("/v1/watch?gen=" + gen).timeout(WATCH).build(),
                    HttpResponse.BodyHandlers.ofString());
                if (answer.statusCode() == 200) {
                    gen = take(GSON.fromJson(answer.body(), Watch.class));
                } else if (answer.statusCode() != 204) { // 204: nothing happened for 15 s
                    throw new IOException("the agent answered " + answer.statusCode());
                }
                if (failures > 0) {
                    log.info("The agent's local API answers again.");
                }
                failures = 0;
            } catch (InterruptedException e) {
                return; // the server stops
            } catch (Exception e) {
                // No connection, a timeout, a 401 or a 5xx: the server runs on with its last settings, and asks again
                // with the same gen.
                long wait = backoff(++failures, ThreadLocalRandom.current().nextDouble());
                log.warning("The agent's local API did not answer the watch (" + e + "); asking again in " + wait + " ms.");
                try {
                    Thread.sleep(wait);
                } catch (InterruptedException stop) {
                    return;
                }
            }
        }
    }

    /** Hands an answer's news to the base, and returns its gen for the next watch. */
    private long take(Watch answer) {
        if (!answer.settings().equals(settings)) {
            settings = answer.settings();
            handler.settings(settings);
        }
        if (answer.registry() != null && !answer.registry().equals(registry)) {
            registry = answer.registry();
            handler.registry(registry);
        }
        answered.countDown();
        answer.console().forEach(handler::console);
        if (answer.drain() && !draining) {
            draining = true;
            handler.drain();
        }
        return answer.gen();
    }

    /**
     * The wait after the nth failed watch in a row: a random time between half and all of a span that doubles from
     * 1 s up to 60 s, so bases never come back all at once. random is between 0 and 1.
     */
    static long backoff(int failures, double random) {
        long span = Math.min(1000L << Math.min(failures - 1, 6), 60_000L);
        return (long) (span / 2 + random * (span / 2));
    }

    /** One answer of the watch. Gson leaves out what the answer lacks, and skips fields it does not know. */
    record Watch(long gen, Map<String, String> settings, boolean drain, List<String> console, Registry registry) {
        Watch {
            settings = settings == null ? Map.of() : Map.copyOf(settings);
            console = console == null ? List.of() : List.copyOf(console);
        }
    }
}
