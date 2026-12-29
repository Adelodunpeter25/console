/** The server answered with an error; the message is its own wording when it sent one. */
export class HttpError extends Error {
	constructor(
		readonly status: number,
		message?: string,
	) {
		super(
			message ||
				(status === 401
					? "Authentication required (HTTP 401)."
					: `Server responded with status ${status}.`),
		);
		this.name = "HttpError";
	}
}

/** No usable answer arrived. The server may or may not have acted on the request. */
export class NetworkError extends Error {
	constructor(message = "Could not reach the server.", options?: ErrorOptions) {
		super(message, options);
		this.name = "NetworkError";
	}
}

/** A control plane error with its stable code, e.g. `invalid_credentials`. */
export class AccountError extends Error {
	constructor(
		readonly status: number,
		readonly code: string,
		message: string,
	) {
		super(message || `Request failed (${status})`);
		this.name = "AccountError";
	}
}

/** `answered` means the server is there, whatever it said. */
export type FailureKind = "unreachable" | "unauthorized" | "answered" | "other";

/** Sorts a failed request by what the caller can do about it. */
export function classifyFailure(error: unknown): FailureKind {
	if (error instanceof NetworkError) return "unreachable";
	if (error instanceof HttpError) return error.status === 401 ? "unauthorized" : "answered";
	return "other";
}

/**
 * True when the network, not the server, ended the exchange, so the request may
 * have been acted on. A 502 to 504 comes from a proxy in front of the server.
 */
export const replyWasLost = (error: unknown) =>
	error instanceof NetworkError ||
	(error instanceof HttpError && error.status >= 502 && error.status <= 504);

/** True when the control plane rejected the saved sign-in. */
export const isSignedOutError = (error: unknown) =>
	error instanceof AccountError && error.status === 401 && error.code === "unauthorized";

/** The HTTP status a failed request was answered with, when it was answered. */
export const httpStatus = (error: unknown) =>
	error instanceof HttpError || error instanceof AccountError ? error.status : undefined;

/** True when the caller's own signal stopped the request. */
export const isAbort = (error: unknown) => error instanceof Error && error.name === "AbortError";

export const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));
