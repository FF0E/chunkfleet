package bridge.core;

import com.google.gson.annotations.SerializedName;
import java.util.List;
import java.util.UUID;

/**
 * The messages between a bridge and the core, and the lobby menu. The same formats exist in Rust in
 * crates/messages; examples/messages holds one example of each, which the tests on both sides read, so the
 * two cannot drift apart. Every message is one JSON object with a {@code type} field (see {@link Json}).
 */
public final class Messages {
    private Messages() {}

    /** The version of the link, as in crates/messages/src/bridge.rs. */
    public static final int PROTOCOL = 3;

    // ------------------------------------------------------------------ bridge to core

    /** The first message after connecting. */
    public record Hello(int protocol, UUID instance, String version, String module, int slots) {}

    /** Sent on every change and every few seconds, from the server's own tick. */
    public record State(ServerState state, boolean accepting, int players) {}

    /** Everyone who is online, and where: on connect, then at most once a second after a change. */
    public record Online(List<OnlinePlayer> players) {}

    /** {@code instance} is null while Velocity still connects the player. */
    public record OnlinePlayer(UUID id, String name, UUID instance) {}

    /** Velocity cannot reach a server, or the server refused a login. */
    public record Problem(UUID server, ProblemKind kind, String detail) {}

    /** A problem reported earlier is gone. */
    public record Recovered(UUID server, ProblemKind kind) {}

    /** The result of a console command or an action on players. */
    public record Result(long id, boolean ok, String detail) {}

    /** The server shuts down. */
    public record Goodbye() {}

    public enum ServerState {
        @SerializedName("starting") STARTING,
        @SerializedName("ready") READY,
        @SerializedName("ending") ENDING
    }

    public enum ProblemKind {
        @SerializedName("unreachable") UNREACHABLE,
        @SerializedName("login_refused") LOGIN_REFUSED
    }

    // ------------------------------------------------------------------ core to bridge

    /**
     * The full list of live instances and of modules: on connect, then after every change. The alternate names here
     * and in LiveInstance read the copy on Velocity's disk when an older bridge saved it, which called a module a
     * game mode.
     */
    public record Registry(long version, boolean settled, String lobby,
                           @SerializedName(value = "modules", alternate = "modes") List<ModuleEntry> modules, List<LiveInstance> instances) {
        public Registry {
            modules = modules == null ? List.of() : List.copyOf(modules);
            instances = instances == null ? List.of() : List.copyOf(instances);
        }

        public static Registry empty() {
            return new Registry(0, false, null, List.of(), List.of());
        }
    }

    public record ModuleEntry(String name, String label, String icon, int order, boolean closing, int players) {}

    public record LiveInstance(UUID id, @SerializedName(value = "module", alternate = "game_mode") String module, String address,
                               int slots, boolean bridge, LiveState state, boolean accepting, boolean closing, int players) {}

    public enum LiveState {
        @SerializedName("starting") STARTING,
        @SerializedName("ready") READY,
        @SerializedName("ending") ENDING,
        @SerializedName("unknown") UNKNOWN
    }

    /** Run this console command. */
    public record Command(long id, String line) {}

    /**
     * Do this to players, and answer with a result. A message to nobody in particular goes to everyone on
     * {@code to}, or without it to everyone online. {@code text} is the message, or the reason for a kick.
     */
    public record Act(long id, Action action, List<UUID> players, UUID to, String text) {
        public Act {
            players = players == null ? List.of() : List.copyOf(players);
        }
    }

    public enum Action {
        @SerializedName("move") MOVE,
        @SerializedName("lobby") LOBBY,
        @SerializedName("message") MESSAGE,
        @SerializedName("kick") KICK
    }

    // ------------------------------------------------------------------ the lobby menu

    /** What Velocity passes to the lobby on the menu channel, as UTF-8 JSON. */
    public record Menu(List<MenuEntry> modules) {}

    /** {@code state} is open, full or offline. */
    public record MenuEntry(String name, String label, String icon, String state, int players) {}
}
