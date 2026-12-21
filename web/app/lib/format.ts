const number = new Intl.NumberFormat("en");
const tenths = new Intl.NumberFormat("en", { minimumFractionDigits: 1, maximumFractionDigits: 1 });
const relative = new Intl.RelativeTimeFormat("en", { numeric: "auto" });
const time = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "medium" });

// mb shows megabytes, with a space that never breaks the line.
export function mb(value: number) {
  return `${number.format(value)}\u00a0MB`;
}

// percent shows a share that is already in percent, such as CPU.
export function percent(value: number) {
  return `${tenths.format(value)}%`;
}

// clock shows a time as the browser's language and time zone write it.
export function clock(iso: string) {
  return time.format(new Date(iso));
}

// ago shows how long before now a time was, such as "3 minutes ago". now is
// when the data was fetched, so the text holds still between fetches.
export function ago(iso: string, now: number) {
  const seconds = Math.round((new Date(iso).getTime() - now) / 1000);
  const units: [Intl.RelativeTimeFormatUnit, number][] = [
    ["day", 86_400],
    ["hour", 3_600],
    ["minute", 60],
  ];
  for (const [unit, size] of units) {
    if (Math.abs(seconds) >= size) return relative.format(Math.round(seconds / size), unit);
  }
  return relative.format(Math.min(seconds, 0), "second");
}

// seconds shows a time given in seconds since 1970, as the agents report it.
export function fromUnix(seconds: number) {
  return new Date(seconds * 1000).toISOString();
}

// short shows the first part of a UUID, which is enough to tell instances apart on a page.
export function short(id: string) {
  return id.slice(0, 8);
}

// The terminal escape sequences that Velocity, Paper and Pumpkin write for
// colours, and other control characters but tabs.
// eslint-disable-next-line no-control-regex
const escapes = /\x1b(\[[0-?]*[ -/]*[@-~]|[@-_])|[\x00-\x08\x0a-\x1f\x7f]/g;

// plain strips a log line of escape sequences and control characters.
export function plain(line: string) {
  return line.replace(escapes, "");
}
