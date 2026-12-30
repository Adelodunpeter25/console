import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import type { TerminalService } from "../core/services/terminal.ts";
import { Store } from "../core/store.ts";

/** The first byte of a binary frame: what follows is raw PTY bytes. */
const DATA_TAG = 0x01;

/** How long a shell may take to answer before the pane says so. */
const OPEN_TIMEOUT_MS = 20_000;
/** The server keeps a shell this long after its socket drops; after that, a redial would start a new one. */
const REATTACH_WINDOW_MS = 60_000;
const REDIAL_DELAYS_MS = [500, 1000, 2000, 4000, 8000];

export type TerminalStatus = { state: "opening" | "running" | "exited" | "error"; message?: string };

/**
 * One shell of one project: the websocket behind a terminal screen. The screen,
 * its scrollback and its shell live here, so switching tabs away and back keeps both.
 */
export class TerminalShell {
	readonly term: Terminal;
	readonly #fit = new FitAddon();
	readonly #service: TerminalService;
	readonly #cwd: string;
	readonly #status = new Store<TerminalStatus>({ state: "opening" });
	#ws?: WebSocket;
	#session?: string;
	#held = "";
	#generation = 0;
	#redials = 0;
	#lostAt = 0;
	#timer?: ReturnType<typeof setTimeout>;
	#closed = false;

	constructor(service: TerminalService, cwd: string) {
		this.#service = service;
		this.#cwd = cwd;
		this.term = new Terminal({
			cursorBlink: true,
			fontFamily: "var(--font-mono, monospace)",
			fontSize: 12.5,
			scrollback: 5000,
			theme: { background: "#00000000" },
		});
		this.term.loadAddon(this.#fit);
		this.term.onData((data) => this.#sendInput(data));
		this.term.onResize(({ cols, rows }) => this.#sendResize(cols, rows));
		// Web fonts arrive after the first fit, and a late resize redraws the shell's line.
		globalThis.document?.fonts?.ready.then(() => this.fit());
		void this.#open();
	}

	get status() {
		return this.#status;
	}

	get cwd() {
		return this.#cwd;
	}

	/** Puts the screen into the page and sizes it to the space it got. */
	mount(element: HTMLElement) {
		if (!this.term.element) this.term.open(element);
		this.fit();
	}

	fit() {
		if (!this.term.element) return;
		try {
			this.#fit.fit();
		} catch {
			// Hidden while fitting; the next show fits again.
		}
	}

	/** Ends the shell for good, when the pane closes it or the chat moves on. */
	dispose() {
		this.#closed = true;
		clearTimeout(this.#timer);
		this.#generation += 1;
		this.#ws?.close();
		this.term.dispose();
	}

	kill = () => {
		if (this.#ws?.readyState === WebSocket.OPEN) this.#ws.send(JSON.stringify({ kill: {} }));
		this.#set({ state: "exited" });
		this.#ws?.close();
	};

	#set(status: TerminalStatus) {
		this.#status.set(status);
	}

	#sendInput(data: string) {
		if (this.#ws?.readyState === WebSocket.OPEN && this.#session) {
			const bytes = new TextEncoder().encode(data);
			const frame = new Uint8Array(bytes.length + 1);
			frame[0] = DATA_TAG;
			frame.set(bytes, 1);
			this.#ws.send(frame);
		} else {
			// The socket is down or the shell has not answered yet; keystrokes wait for it.
			this.#held = (this.#held + data).slice(-16 * 1024);
		}
	}

	#sendResize(cols: number, rows: number) {
		if (this.#ws?.readyState === WebSocket.OPEN && this.#session) {
			this.#ws.send(JSON.stringify({ resize: { cols, rows } }));
		}
	}

	async #open() {
		const generation = ++this.#generation;
		this.#set({ state: "opening" });
		let address: string;
		try {
			address = await this.#service.url({ cwd: this.#cwd, cols: this.term.cols || 80, rows: this.term.rows || 24, session: this.#session });
		} catch {
			if (generation === this.#generation && !this.#closed) this.#set({ state: "error", message: "Could not open the terminal." });
			return;
		}
		if (generation !== this.#generation || this.#closed) return;
		const ws = new WebSocket(address);
		ws.binaryType = "arraybuffer";
		this.#ws = ws;
		const timeout = setTimeout(() => {
			if (generation === this.#generation) this.#dropped(new Error("The terminal took too long to start."));
		}, OPEN_TIMEOUT_MS);

		ws.onmessage = (event) => {
			if (generation !== this.#generation) return;
			if (typeof event.data === "string") {
				this.#control(JSON.parse(event.data));
				return;
			}
			const frame = new Uint8Array(event.data);
			if (frame.length > 1 && frame[0] === DATA_TAG) this.term.write(frame.subarray(1));
		};
		ws.onclose = () => {
			clearTimeout(timeout);
			if (generation === this.#generation) this.#dropped(new Error("Connection lost."));
		};
		ws.onerror = () => {
			clearTimeout(timeout);
			if (generation === this.#generation) this.#dropped(new Error("Connection lost."));
		};
	}

	#control(message: { spawned?: { id: string }; exit?: unknown; error?: { message: string } }) {
		if (message.spawned) {
			this.#session = message.spawned.id;
			this.#redials = 0;
			this.#lostAt = 0;
			this.#set({ state: "running" });
			if (this.#held) {
				this.#sendInputNow(this.#held);
				this.#held = "";
			}
		} else if (message.error) {
			this.#set({ state: "error", message: message.error.message });
		} else if (message.exit !== undefined) {
			this.#set({ state: "exited" });
		}
	}

	#sendInputNow(data: string) {
		const bytes = new TextEncoder().encode(data);
		const frame = new Uint8Array(bytes.length + 1);
		frame[0] = DATA_TAG;
		frame.set(bytes, 1);
		this.#ws?.send(frame);
	}

	#dropped(cause: Error) {
		if (this.#closed || this.#status.get().state === "exited") return;
		this.#session = undefined;
		if (this.#lostAt === 0) this.#lostAt = Date.now();
		if (Date.now() - this.#lostAt >= REATTACH_WINDOW_MS) {
			this.#set({ state: "error", message: cause.message });
			return;
		}
		const delay = REDIAL_DELAYS_MS[Math.min(this.#redials, REDIAL_DELAYS_MS.length - 1)];
		this.#redials += 1;
		clearTimeout(this.#timer);
		this.#timer = setTimeout(() => void this.#open(), delay);
	}
}

/**
 * The shells of one server, one per project directory, kept while the workspace is open.
 */
export class TerminalShells {
	readonly #shells = new Map<string, TerminalShell>();

	constructor(readonly service: TerminalService) {}

	get(cwd: string): TerminalShell {
		let shell = this.#shells.get(cwd);
		if (!shell) {
			shell = new TerminalShell(this.service, cwd);
			this.#shells.set(cwd, shell);
		}
		return shell;
	}

	close(cwd: string) {
		this.#shells.get(cwd)?.dispose();
		this.#shells.delete(cwd);
	}

	list(): readonly TerminalShell[] {
		return [...this.#shells.values()];
	}
}
