package bridge.velocity;

import bridge.core.Messages.LiveInstance;
import bridge.core.Messages.LiveState;
import bridge.core.Messages.Menu;
import bridge.core.Messages.MenuEntry;
import bridge.core.Messages.ModeEntry;
import bridge.core.Messages.Registry;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Optional;
import java.util.UUID;
import java.util.function.Function;

/**
 * Where a player goes, as plain functions of the registry and Velocity's own counts, so they can be tested
 * without a proxy. Velocity's bridge is the only part that moves players, so its counts, including players it
 * has sent and who have not arrived yet, are always current, while the registry's are not.
 */
public final class Routing {
    private Routing() {}

    /** What the router knows of one instance right now. */
    public record Candidate(LiveInstance instance, boolean answers, int players) {}

    /**
     * Whether a player may be sent: ready, accepting players, not closing, and with room. A server with a
     * bridge reports its own state; one without counts as ready once it answers Velocity's status request.
     */
    public static boolean joinable(Candidate c, boolean modeClosing) {
        LiveInstance i = c.instance();
        boolean ready = i.bridge() ? i.state() == LiveState.READY || i.state() == LiveState.UNKNOWN && c.answers() : c.answers();
        return ready && i.accepting() && !i.closing() && !modeClosing && c.players() < i.slots();
    }

    /**
     * Of the joinable candidates other than {@code except}, the fullest, so players fill one server before the
     * next, or for lobbies the emptiest, so lobbies share the load.
     */
    public static Optional<Candidate> pick(List<Candidate> candidates, boolean fullest, boolean modeClosing, UUID except) {
        Comparator<Candidate> byPlayers = Comparator.comparingInt(Candidate::players);
        return candidates.stream()
            .filter(c -> !c.instance().id().equals(except))
            .filter(c -> joinable(c, modeClosing))
            .max(fullest ? byPlayers : byPlayers.reversed());
    }

    /**
     * The lobby menu: every game mode with a label except the lobby itself, in the order the packages set, then
     * by name.
     */
    public static Menu menu(Registry registry, Function<LiveInstance, Candidate> look) {
        List<MenuEntry> entries = new ArrayList<>();
        registry.modes().stream()
            .filter(m -> m.label() != null && !m.label().isBlank() && !m.name().equals(registry.lobby()))
            .sorted(Comparator.comparingInt(ModeEntry::order).thenComparing(ModeEntry::name))
            .forEach(mode -> {
                List<Candidate> candidates = registry.instances().stream().filter(i -> i.gameMode().equals(mode.name())).map(look).toList();
                int players = candidates.stream().mapToInt(Candidate::players).sum();
                String state = candidates.stream().anyMatch(c -> joinable(c, mode.closing())) ? "open"
                    : candidates.stream().anyMatch(Candidate::answers) && !mode.closing() ? "full" : "offline";
                entries.add(new MenuEntry(mode.name(), mode.label(), mode.icon() == null || mode.icon().isBlank() ? "paper" : mode.icon(), state, players));
            });
        return new Menu(entries);
    }
}
