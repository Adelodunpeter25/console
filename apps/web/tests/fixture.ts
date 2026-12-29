import { readFileSync } from "node:fs";

/** A golden fixture shared with the Go, Rust and Kotlin decode suites. */
export function fixture(path: string) {
	const url = new URL(`../../../proto/testdata/${path}`, import.meta.url);
	return JSON.parse(readFileSync(url, "utf8"));
}
