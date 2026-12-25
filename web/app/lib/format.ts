const number = new Intl.NumberFormat("en");
const tenths = new Intl.NumberFormat("en", { minimumFractionDigits: 1, maximumFractionDigits: 1 });
const relative = new Intl.RelativeTimeFormat("en", { numeric: "auto" });
const time = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "medium" });

const oneDecimal = new Intl.NumberFormat("en", { maximumFractionDigits: 1 });

// size shows an amount given in MB as people say it: 512 MB, 1.5 GB, 252 GB. The space never breaks the line.
export function size(mb: number) {
  if (mb < 1024) return `${number.format(mb)}\u00a0MB`;
  const gb = mb / 1024;
  return `${gb >= 100 ? number.format(Math.round(gb)) : oneDecimal.format(gb)}\u00a0GB`;
}

// used shows how much of a limit is taken, such as "2.6 of 3 GB".
export function used(mb: number, limit: number) {
  const [a, b] = [size(mb), size(limit)];
  const unit = b.slice(-2);
  return a.endsWith(unit) ? `${a.slice(0, -3)} of ${b}` : `${a} of ${b}`;
}

// bytes shows the size of a file.
export function bytes(n: number) {
  if (n < 1024 * 1024) return `${number.format(Math.max(1, Math.round(n / 1024)))}\u00a0KB`;
  return size(Math.round(n / (1024 * 1024)));
}

// percent shows a share that is already in percent, such as CPU.
export function percent(value: number) {
  return `${tenths.format(value)}%`;
}

// capital writes a program's name as a sentence begins: "paper 26.3 build 277" becomes "Paper 26.3 build 277".
export function capital(text: string) {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

// ticks shows how many ticks a second a world makes, such as "20" or "8".
export function ticks(value: number) {
  return number.format(Math.round(value));
}

// clock shows a time as the browser's language and time zone write it.
export function clock(iso: string) {
  return time.format(new Date(iso));
}

const day = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });

// when shows a time to the minute, for lists.
export function when(iso: string) {
  return day.format(new Date(iso));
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
