import { errorText } from "$lib/core/errors.ts";
import type { SttService } from "$lib/core/services/stt.ts";
import { type Readable, Store } from "$lib/core/store.ts";

export type DictationState = {
	/** A speech-to-text provider is set up on the server. */
	enabled: boolean;
	recording: boolean;
	transcribing: boolean;
	elapsedSecs: number;
	/** Mic levels, 0 to 1, newest last. */
	levels: readonly number[];
	error?: string;
};

const SAMPLE_RATE = 16_000;
const MAX_LEVELS = 80;

/** Records the mic as 16 kHz mono WAV, the format the desktop sends, and returns the words. */
export class Dictation {
	readonly #stt: SttService;
	readonly #state = new Store<DictationState>({
		enabled: false,
		recording: false,
		transcribing: false,
		elapsedSecs: 0,
		levels: [],
	});
	#take?: { stream: MediaStream; context: AudioContext; node: ScriptProcessorNode; chunks: Float32Array[]; startedAt: number; timer: number };

	constructor(stt: SttService) {
		this.#stt = stt;
	}

	get state(): Readable<DictationState> {
		return this.#state;
	}

	/** Asks the server whether dictation is set up; call when the composer opens. */
	async refresh() {
		try {
			this.#patch({ enabled: await this.#stt.configured() });
		} catch {
			this.#patch({ enabled: false });
		}
	}

	dismissError = () => this.#patch({ error: undefined });

	/** Starts a take when idle, and stops it and transcribes when one is running. */
	async toggle(): Promise<string | undefined> {
		const now = this.#state.get();
		if (now.transcribing || !now.enabled) return;
		if (this.#take) return this.#finish(true);
		await this.#start();
	}

	cancel() {
		void this.#finish(false);
	}

	async #start() {
		try {
			const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
			const context = new AudioContext();
			const node = context.createScriptProcessor(4096, 1, 1);
			const chunks: Float32Array[] = [];
			node.onaudioprocess = (event) => {
				const samples = new Float32Array(event.inputBuffer.getChannelData(0));
				chunks.push(samples);
				let peak = 0;
				for (const sample of samples) peak = Math.max(peak, Math.abs(sample));
				this.#patch({ levels: [...this.#state.get().levels, Math.min(1, peak * 2.5)].slice(-MAX_LEVELS) });
			};
			const source = context.createMediaStreamSource(stream);
			source.connect(node);
			node.connect(context.destination);
			const startedAt = Date.now();
			const timer = window.setInterval(() => this.#patch({ elapsedSecs: Math.floor((Date.now() - startedAt) / 1000) }), 500);
			this.#take = { stream, context, node, chunks, startedAt, timer };
			this.#patch({ recording: true, elapsedSecs: 0, levels: [], error: undefined });
		} catch {
			this.#patch({ error: "Microphone access was denied" });
		}
	}

	async #finish(transcribe: boolean): Promise<string | undefined> {
		const take = this.#take;
		if (!take) return;
		this.#take = undefined;
		clearInterval(take.timer);
		take.node.disconnect();
		for (const track of take.stream.getTracks()) track.stop();
		const rate = take.context.sampleRate;
		void take.context.close();
		if (!transcribe) {
			this.#patch({ recording: false, levels: [] });
			return;
		}
		this.#patch({ recording: false, transcribing: true });
		try {
			const text = (await this.#stt.transcribe(encodeWav(take.chunks, rate))).trim();
			this.#patch({ transcribing: false, levels: [] });
			return text || undefined;
		} catch (error) {
			this.#patch({ transcribing: false, levels: [], error: errorText(error) });
		}
	}

	#patch(change: Partial<DictationState>) {
		this.#state.set({ ...this.#state.get(), ...change });
	}
}

function encodeWav(chunks: Float32Array[], rate: number): Blob {
	const length = chunks.reduce((sum, chunk) => sum + chunk.length, 0);
	const step = rate / SAMPLE_RATE;
	const count = Math.floor(length / step);
	const flat = new Float32Array(length);
	let at = 0;
	for (const chunk of chunks) {
		flat.set(chunk, at);
		at += chunk.length;
	}
	const view = new DataView(new ArrayBuffer(44 + count * 2));
	const text = (offset: number, value: string) => [...value].forEach((char, i) => view.setUint8(offset + i, char.charCodeAt(0)));
	text(0, "RIFF");
	view.setUint32(4, 36 + count * 2, true);
	text(8, "WAVEfmt ");
	view.setUint32(16, 16, true);
	view.setUint16(20, 1, true);
	view.setUint16(22, 1, true);
	view.setUint32(24, SAMPLE_RATE, true);
	view.setUint32(28, SAMPLE_RATE * 2, true);
	view.setUint16(32, 2, true);
	view.setUint16(34, 16, true);
	text(36, "data");
	view.setUint32(40, count * 2, true);
	for (let i = 0; i < count; i++) {
		const sample = Math.max(-1, Math.min(1, flat[Math.floor(i * step)] ?? 0));
		view.setInt16(44 + i * 2, sample * 0x7fff, true);
	}
	return new Blob([view], { type: "audio/wav" });
}
