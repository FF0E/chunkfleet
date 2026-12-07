package io.github.ff0e.chunkfleet.base.core;

import static java.nio.charset.StandardCharsets.UTF_8;
import static java.util.concurrent.TimeUnit.SECONDS;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpServer;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.time.Duration;
import java.util.List;
import java.util.Map;
import java.util.concurrent.BlockingQueue;
import java.util.concurrent.CopyOnWriteArrayList;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.logging.Logger;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;

/** The watch loop and the posts against a real HTTP server standing in for the agent's local API. */
class AgentTest {
    private HttpServer server;
    private String url;

    @BeforeEach
    void listen() throws IOException {
        server = HttpServer.create(new InetSocketAddress("127.0.0.1", 0), 0);
        server.start();
        url = "http://127.0.0.1:" + server.getAddress().getPort();
    }

    @AfterEach
    void close() {
        server.stop(0);
    }

    @Test
    void backoffDoublesFromOneSecondUpToAMinute() {
        long[] spans = {1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000};
        for (int n = 1; n <= spans.length; n++) {
            assertEquals(spans[n - 1] / 2, Agent.backoff(n, 0), "shortest wait after failure " + n);
            long longest = Agent.backoff(n, 0.999999);
            assertTrue(longest < spans[n - 1] && longest > spans[n - 1] * 0.99, "longest wait after failure " + n);
        }
        assertEquals(30_000, Agent.backoff(500, 0), "many failures in a row");
    }

    @Test
    void watchFollowsTheGenAndKeepsItAcrossAFailure() throws Exception {
        // The agent's answers in turn: news with console lines, a registry view and a field the base does not know, a
        // hold without news, a failure, then a change and the drain, without a view. After those it holds with a 204.
        BlockingQueue<String[]> answers = new LinkedBlockingQueue<>(List.of(
            new String[] {"200", "{\"gen\":1,\"settings\":{\"motd\":\"Hello\"},\"drain\":false,\"console\":[\"list\",\"say hi\"],\"later\":1,"
                + "\"registry\":{\"components\":[{\"name\":\"bedwars\",\"role\":\"mode\",\"state\":\"open\",\"instances\":[]},"
                + "{\"name\":\"smp\",\"role\":\"mode\",\"state\":\"open\",\"instances\":[{\"name\":\"smp-1\",\"address\":\"127.0.0.1:30067\",\"joinable\":true}]}]}}"},
            new String[] {"204", ""},
            new String[] {"500", "{\"error\":\"broken\"}"},
            new String[] {"200", "{\"gen\":2,\"settings\":{\"motd\":\"Hi\"},\"drain\":true}"}));
        List<String> asked = new CopyOnWriteArrayList<>();
        server.createContext("/v1/watch", exchange -> {
            asked.add(exchange.getRequestURI().getQuery() + " " + exchange.getRequestHeaders().getFirst("Authorization"));
            String[] answer = answers.poll();
            if (answer == null) {
                sleep(50);
                answer = new String[] {"204", ""};
            }
            reply(exchange, Integer.parseInt(answer[0]), answer[1]);
        });
        BlockingQueue<String> heard = new LinkedBlockingQueue<>();
        Agent agent = new Agent(url, "t0ken", new Agent.Handler() {
            @Override
            public void settings(Map<String, String> settings) {
                heard.add("settings " + settings);
            }

            @Override
            public void console(String line) {
                heard.add("console " + line);
            }

            @Override
            public void drain() {
                heard.add("drain");
            }

            @Override
            public void registry(Registry registry) {
                heard.add("registry " + registry.components());
            }
        }, Logger.getLogger("test"));
        agent.start();
        try {
            assertTrue(agent.awaitFirstAnswer(Duration.ofSeconds(5)));
            String registry = "registry [Component[name=bedwars, role=mode, state=open, instances=[]], Component[name=smp, role=mode, "
                + "state=open, instances=[Instance[name=smp-1, address=127.0.0.1:30067, joinable=true]]]]";
            for (String want : List.of("settings {motd=Hello}", registry, "console list", "console say hi", "settings {motd=Hi}", "drain")) {
                assertEquals(want, heard.poll(5, SECONDS));
            }
            for (int i = 0; i < 100 && asked.size() < 5; i++) {
                sleep(50);
            }
            String bearer = " Bearer t0ken";
            assertEquals(List.of("gen=0" + bearer, "gen=1" + bearer, "gen=1" + bearer, "gen=1" + bearer, "gen=2" + bearer),
                asked.subList(0, 5));
            assertNull(heard.poll(300, TimeUnit.MILLISECONDS), "holds without news bring nothing, and the drain comes once");
        } finally {
            agent.stop();
        }
    }

    @Test
    void statusesAndEventsReachTheAgentAsJson() throws Exception {
        BlockingQueue<String> posted = new LinkedBlockingQueue<>();
        server.createContext("/v1/", exchange -> {
            posted.add(exchange.getRequestMethod() + " " + exchange.getRequestURI().getPath() + " "
                + exchange.getRequestHeaders().getFirst("Content-Type") + " " + new String(exchange.getRequestBody().readAllBytes(), UTF_8));
            reply(exchange, 204, "");
        });
        Agent agent = new Agent(url, "t0ken", null, Logger.getLogger("test"));
        agent.status(new Status(true, false, 3, null));
        assertEquals("POST /v1/status application/json {\"ready\":true,\"joinable\":false,\"players\":3}", posted.poll(5, SECONDS));
        agent.status(new Status(true, true, 0, "waiting"));
        assertEquals("POST /v1/status application/json {\"ready\":true,\"joinable\":true,\"players\":0,\"phase\":\"waiting\"}",
            posted.poll(5, SECONDS));
        agent.event(Map.of("kind", "recovered"));
        assertEquals("POST /v1/events application/json {\"kind\":\"recovered\"}", posted.poll(5, SECONDS));
    }

    private static void reply(HttpExchange exchange, int status, String body) throws IOException {
        byte[] bytes = body.getBytes(UTF_8);
        exchange.sendResponseHeaders(status, bytes.length == 0 ? -1 : bytes.length);
        exchange.getResponseBody().write(bytes);
        exchange.close();
    }

    private static void sleep(long millis) {
        try {
            Thread.sleep(millis);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }
}
