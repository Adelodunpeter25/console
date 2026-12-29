import type { RunEvent } from "./types/events.ts";

/** Asks the server to leave out the copy of a step's text that closes the step. */
export const TEXT_ONCE_HEADERS = { "X-Text-Once": "1" };

/** Collects the text of one connection's current step and puts it back in the closing frame. */
export class StepText {
	#text = "";
	#thinking = "";

	restore(event: RunEvent): RunEvent {
		switch (event.type) {
			case "modelStreamStart":
				this.#reset();
				return event;
			case "text":
				this.#text += event.text;
				return event;
			case "thinking":
				this.#thinking += event.text;
				return event;
			case "modelStreamEnd": {
				const text = this.#text;
				const thinking = this.#thinking;
				this.#reset();
				if (!event.message || !event.textStreamed) return event;
				const parts = event.message.parts.map((part) => {
					if (part.type === "text") return { ...part, text };
					return part.type === "thinking" ? { ...part, text: thinking } : part;
				});
				return { ...event, message: { ...event.message, parts } };
			}
			default:
				return event;
		}
	}

	#reset() {
		this.#text = "";
		this.#thinking = "";
	}
}
