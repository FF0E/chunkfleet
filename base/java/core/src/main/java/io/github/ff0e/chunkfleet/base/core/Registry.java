package io.github.ff0e.chunkfleet.base.core;

import java.util.List;

/**
 * The registry view that Velocity's base gets with its watch, as docs/local-api.md describes it under "The
 * registry view": every lobby and mode component, with its state and the address of each running instance and whether
 * it takes players now.
 */
public record Registry(List<Component> components) {
    public Registry {
        components = components == null ? List.of() : List.copyOf(components);
    }

    /**
     * A component, whose name is the server name players are sent to. Its role is lobby or mode, and its state open,
     * starting, full or offline, as in the lobby's menu; null from a panel older than on demand modes.
     */
    public record Component(String name, String role, String state, List<Instance> instances) {
        public Component {
            instances = instances == null ? List.of() : List.copyOf(instances);
        }
    }

    /** A running instance: its name, such as smp-1, where Velocity dials it, as host:port, and whether it takes players. */
    public record Instance(String name, String address, boolean joinable) {}
}
