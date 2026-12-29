/** Strings, so that nothing inside one counts, and the brackets that open or close a level. */
const TOKEN = /"[^"\\]*(?:\\.[^"\\]*)*"|[{}[\]]/g;
const INTEGER_VALUE = /\s*:\s*(-?\d+)\s*[,}]/y;

/**
 * Reads an integer field of the outermost object in a JSON text without the
 * rounding `JSON.parse` does above 2^53. Not every browser gives a reviver the
 * source text yet, which would do the same.
 */
export function exactInteger(json: string, key: string): bigint | undefined {
	const name = JSON.stringify(key);
	let depth = 0;
	for (const { 0: token, index } of json.matchAll(TOKEN)) {
		if (token === "{" || token === "[") depth += 1;
		else if (token === "}" || token === "]") depth -= 1;
		else if (depth === 1 && token === name) {
			INTEGER_VALUE.lastIndex = index + token.length;
			const value = INTEGER_VALUE.exec(json)?.[1];
			if (value !== undefined) return BigInt(value);
		}
	}
	return undefined;
}
