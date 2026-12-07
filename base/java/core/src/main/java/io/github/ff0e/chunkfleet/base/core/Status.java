package io.github.ff0e.chunkfleet.base.core;

/**
 * The status a base posts, every 10 s and at once when a field changes, with the fields of docs/local-api.md,
 * "The status". A null phase is left out.
 */
public record Status(boolean ready, boolean joinable, int players, String phase) {}
