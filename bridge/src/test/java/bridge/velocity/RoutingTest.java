package bridge.velocity;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import bridge.core.Messages.LiveInstance;
import bridge.core.Messages.LiveState;
import bridge.core.Messages.ModuleEntry;
import bridge.core.Messages.Registry;
import bridge.velocity.Routing.Candidate;
import java.util.List;
import java.util.Optional;
import java.util.UUID;
import org.junit.jupiter.api.Test;

class RoutingTest {
    private static LiveInstance inst(int n, String module, boolean bridge, LiveState state, boolean accepting, int slots) {
        return new LiveInstance(new UUID(0, n), module, "127.0.0.1:" + (30000 + n), slots, bridge, state, accepting, false, 0);
    }

    @Test
    void joinable() {
        assertTrue(Routing.joinable(new Candidate(inst(1, "smp", false, LiveState.STARTING, true, 10), true, 3), false), "without a bridge, answering is ready");
        assertFalse(Routing.joinable(new Candidate(inst(1, "smp", false, LiveState.READY, true, 10), false, 3), false), "without a bridge, silence is not ready");
        assertTrue(Routing.joinable(new Candidate(inst(2, "bw", true, LiveState.READY, true, 16), false, 3), false), "a bridge reports its own state");
        assertFalse(Routing.joinable(new Candidate(inst(2, "bw", true, LiveState.READY, false, 16), true, 3), false), "a started match accepts nobody");
        assertFalse(Routing.joinable(new Candidate(inst(2, "bw", true, LiveState.READY, true, 16), true, 16), false), "full");
        assertFalse(Routing.joinable(new Candidate(inst(2, "bw", true, LiveState.READY, true, 16), true, 3), true), "the module closes");
    }

    @Test
    void picksFullestForGamesAndEmptiestForLobbies() {
        List<Candidate> c = List.of(
            new Candidate(inst(1, "bw", true, LiveState.READY, true, 16), true, 4),
            new Candidate(inst(2, "bw", true, LiveState.READY, true, 16), true, 10),
            new Candidate(inst(3, "bw", true, LiveState.READY, true, 16), true, 16),
            new Candidate(inst(4, "bw", true, LiveState.READY, false, 16), true, 12));
        assertEquals(new UUID(0, 2), Routing.pick(c, true, false, null).get().instance().id());
        assertEquals(new UUID(0, 1), Routing.pick(c, false, false, null).get().instance().id());
        assertEquals(new UUID(0, 1), Routing.pick(c, true, false, new UUID(0, 2)).get().instance().id(), "the next one after a refused join");
        assertEquals(Optional.empty(), Routing.pick(c, true, true, null));
    }

    @Test
    void aModuleIsOpenFullOrOffline() {
        Candidate room = new Candidate(inst(1, "smp", false, LiveState.READY, true, 10), true, 3);
        Candidate full = new Candidate(inst(2, "smp", false, LiveState.READY, true, 10), true, 10);
        Candidate silent = new Candidate(inst(3, "smp", false, LiveState.READY, true, 10), false, 0);
        assertEquals("open", Routing.state(List.of(full, room), false));
        assertEquals("full", Routing.state(List.of(full, silent), false));
        assertEquals("offline", Routing.state(List.of(silent), false));
        assertEquals("offline", Routing.state(List.of(), false));
        assertEquals("offline", Routing.state(List.of(room), true), "a module that closes takes nobody");
    }

    @Test
    void menu() {
        Registry r = new Registry(1, true, "lobby", List.of(
            new ModuleEntry("lobby", "Lobby", "compass", 0, false, 0),
            new ModuleEntry("smp-pumpkin", "SMP on Pumpkin", "", 2, false, 0),
            new ModuleEntry("smp-paper", "SMP on Paper", "grass_block", 1, false, 0),
            new ModuleEntry("hidden", null, null, 0, false, 0)),
            List.of(inst(1, "smp-paper", false, LiveState.READY, true, 50)));
        var menu = Routing.menu(r, i -> new Candidate(i, true, 2));
        assertEquals(List.of("smp-paper", "smp-pumpkin"), menu.modules().stream().map(e -> e.name()).toList());
        assertEquals("open", menu.modules().get(0).state());
        assertEquals(2, menu.modules().get(0).players());
        assertEquals("offline", menu.modules().get(1).state());
        assertEquals("paper", menu.modules().get(1).icon(), "a module without an icon gets paper");
    }
}
