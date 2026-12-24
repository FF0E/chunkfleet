// The core's panel API. Requests carry the session cookie, which the browser adds by itself, so the
// app never holds the admin password after signing in.

export class ApiError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

// request sends a request to the core and answers with its JSON. A body that is a FormData goes as it
// is, any other as JSON. A refusal throws an ApiError with the core's reason.
export async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  const init: RequestInit = { method };
  if (body instanceof FormData) {
    init.body = body;
  } else if (body !== undefined) {
    init.body = JSON.stringify(body);
    init.headers = { "Content-Type": "application/json" };
  }
  let response: Response;
  try {
    response = await fetch(path, init);
  } catch {
    throw new ApiError(0, "the core does not answer");
  }
  if (!response.ok) {
    const answer = (await response.json().catch(() => null)) as { error?: string } | null;
    throw new ApiError(response.status, answer?.error ?? `the core answered ${response.status} ${response.statusText}`);
  }
  return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
}

export function isUnauthorized(error: unknown) {
  return error instanceof ApiError && error.status === 401;
}

// sentence shows an error as a sentence: the core's reasons are lowercase, without a full stop.
export function sentence(error: unknown) {
  const text = error instanceof Error ? error.message : String(error);
  // An address at the start stays as it is written.
  const capital = /^[a-z]+:\/\//.test(text) ? text : text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?]$/.test(capital) ? capital : `${capital}.`;
}
