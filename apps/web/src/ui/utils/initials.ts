/** The letter an avatar shows: the first of the name, else of the email. */
export function initialOf(name: string, email: string): string {
	const [first = "?"] = [...(name.trim() || email.trim())];
	return first.toUpperCase();
}
