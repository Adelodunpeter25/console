/** Order matters: most browsers also name Chrome or Safari, and an iPad names a Mac. */
const BROWSERS: [RegExp, string][] = [
	[/\bEdg/, "Edge"],
	[/\bOPR\//, "Opera"],
	[/\b(Firefox|FxiOS)\//, "Firefox"],
	[/\b(Chrome|CriOS)\//, "Chrome"],
	[/\bSafari\//, "Safari"],
];

const SYSTEMS: [RegExp, string][] = [
	[/iPhone/, "iPhone"],
	[/iPad/, "iPad"],
	[/Android/, "Android"],
	[/Mac OS X/, "macOS"],
	[/Windows/, "Windows"],
	[/CrOS/, "ChromeOS"],
	[/Linux/, "Linux"],
];

/** "Chrome on macOS", for the account's list of devices. */
export function browserName(userAgent: string): string {
	const find = (names: [RegExp, string][]) => names.find(([test]) => test.test(userAgent))?.[1];
	const system = find(SYSTEMS);
	return `${find(BROWSERS) ?? "Browser"}${system ? ` on ${system}` : ""}`;
}
