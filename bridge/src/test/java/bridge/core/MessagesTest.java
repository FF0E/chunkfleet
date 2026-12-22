package bridge.core;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import com.google.gson.JsonElement;
import com.google.gson.JsonParser;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.stream.Stream;
import org.junit.jupiter.api.Test;

/** Every example in examples/messages that the bridge handles must read and write back unchanged, as in Rust. */
class MessagesTest {
    private static final Path EXAMPLES = Path.of(System.getProperty("examples", "../examples/messages"));

    @Test
    void examplesRoundTrip() throws IOException {
        List<Path> files;
        try (Stream<Path> s = Files.list(EXAMPLES)) {
            files = s.filter(p -> p.getFileName().toString().matches("(bridge-from|bridge-to|menu)\\..*json")).sorted().toList();
        }
        assertTrue(files.size() >= 9, "only " + files.size() + " examples in " + EXAMPLES);
        for (Path file : files) {
            String text = Files.readString(file);
            JsonElement original = JsonParser.parseString(text);
            JsonElement again = file.getFileName().toString().startsWith("menu")
                ? Json.GSON.toJsonTree(Json.GSON.fromJson(text, Messages.Menu.class))
                : Json.tree(Json.decode(text));
            assertEquals(original, again, file.getFileName() + " changed on its way through Java");
        }
    }

    /** The list an older bridge left on Velocity's disk still brings players into the lobby. */
    @Test
    void readsTheNamesFromBeforeTheRename() {
        Messages.Registry saved = Json.GSON.fromJson("""
            {"version": 7, "settled": true, "lobby": "lobby", "modes": [{"name": "lobby", "order": 0, "closing": false, "players": 0}],
             "instances": [{"id": "00000000-0000-0000-0000-000000000001", "game_mode": "lobby", "address": "127.0.0.1:30000", "slots": 100}]}
            """, Messages.Registry.class);
        assertEquals("lobby", saved.modules().getFirst().name());
        assertEquals("lobby", saved.instances().getFirst().module());
    }
}
