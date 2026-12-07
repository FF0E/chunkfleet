// The panel's admin API (docs/panel.md). Requests carry the login
// cookie, which the browser adds by itself, so the app never holds the token.

export class ApiError extends Error {
  readonly status: number;

  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

// request sends a request to the panel and answers with its JSON. A body that
// is a file goes as it is, any other as JSON. A refusal throws an ApiError
// with the panel's reason.
export async function request<T>(method: string, path: string, body?: unknown): Promise<T> {
  const init: RequestInit = { method };
  if (body instanceof Blob) {
    init.body = body;
  } else if (body !== undefined) {
    init.body = JSON.stringify(body);
    init.headers = { "Content-Type": "application/json" };
  }
  let response: Response;
  try {
    response = await fetch(path, init);
  } catch {
    throw new ApiError(0, "the panel does not answer");
  }
  if (!response.ok) {
    const answer = (await response.json().catch(() => null)) as { error?: string } | null;
    throw new ApiError(response.status, answer?.error ?? `the panel answered ${response.status} ${response.statusText}`);
  }
  return response.status === 204 ? (undefined as T) : ((await response.json()) as T);
}

export function isUnauthorized(error: unknown) {
  return error instanceof ApiError && error.status === 401;
}

// sentence shows an error as a sentence: the panel's reasons are lowercase,
// without a full stop, such as `no instance "game-9"`.
export function sentence(error: unknown) {
  const text = error instanceof Error ? error.message : String(error);
  const capital = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?]$/.test(capital) ? capital : `${capital}.`;
}
