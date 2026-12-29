/** The host worth asking a favicon service about; nothing for local, private or bare-IP targets. */
export function faviconHost(url: string): string | undefined {
	const match = /^\s*(?:https?:\/\/|www\.)(.*)$/i.exec(url);
	if (!match) return undefined;
	const authority = match[1].split(/[/?#]/)[0].split("@").at(-1) ?? "";
	const host = authority.split(":")[0].toLowerCase();
	if (!host.includes(".") || host === "localhost" || /\.(?:localhost|local|internal)$/.test(host)) return undefined;
	if (/^[\d.]+$/.test(host) || isPrivate(host)) return undefined;
	return host;
}

const isPrivate = (host: string) => {
	const [first, second] = host.split(".").map(Number);
	return first === 10 || first === 127 || first === 0 || (first === 172 && second >= 16 && second <= 31) || (first === 192 && second === 168) || (first === 169 && second === 254);
};

export const faviconUrl = (host: string) =>
	`https://t1.gstatic.com/faviconV2?client=SOCIAL&type=FAVICON&fallback_opts=TYPE,SIZE,URL&url=http://${host}&size=32`;
