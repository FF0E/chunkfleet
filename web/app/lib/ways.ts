// Which way a connection to an address takes. An address of the machine itself is a call that never leaves
// the machine. A private address is a direct way over a private network. Anything else is a public name,
// which leads through the tunnel that publishes it.
export type Way = "local" | "private" | "public";

function host(address: string) {
  const rest = address.includes("://") ? address.split("://")[1] : address;
  if (rest.startsWith("[")) return rest.slice(1).split("]")[0];
  return rest.split(/[:/]/)[0];
}

export function wayTo(address: string): Way {
  const h = host(address).toLowerCase();
  if (h === "localhost" || h === "::1" || /^127\./.test(h)) return "local";
  const part = h.split(".").map(Number);
  const v4 = part.length === 4 && part.every((n) => Number.isInteger(n) && n >= 0 && n <= 255);
  if (v4) {
    const [a, b] = part;
    // 10.x, 172.16 to 172.31, 192.168.x, and 100.64 to 100.127, which WireGuard services such as Tailscale use.
    if (a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 100 && b >= 64 && b <= 127))
      return "private";
    return "public";
  }
  // fc00::/7 holds the private addresses of IPv6.
  if (/^f[cd][0-9a-f]{2}:/.test(h)) return "private";
  return "public";
}

// The same in words, for a call to the core.
export function wayToCore(address: string) {
  const way = wayTo(address);
  if (way === "local") return "directly, on the core's own machine";
  if (way === "private") return "directly, over a private network";
  return "through Cloudflare";
}
