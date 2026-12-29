/** Times offered as one tap in the custom snooze picker. */
export const SNOOZE_TIMES = ["09:00", "13:00", "18:00"] as const;

/** A time the user typed: 14:30, 2:30pm, 2pm, 14.30, 1430 or 930. Nothing when it is not one. */
export function parseTime(text: string): { hour: number; minute: number } | undefined {
	const value = text.trim().toUpperCase().replaceAll(" ", "");
	const clock = /^(\d{1,2})[:.](\d{2})$/.exec(value);
	if (clock) return within(Number(clock[1]), Number(clock[2]));
	const meridiem = /^(\d{1,2})(?::(\d{2}))?(AM|PM)$/.exec(value);
	if (meridiem) {
		const hour = Number(meridiem[1]);
		if (hour < 1 || hour > 12) return undefined;
		return within((hour % 12) + (meridiem[3] === "PM" ? 12 : 0), Number(meridiem[2] ?? 0));
	}
	const digits = value.replace(/\D/g, "");
	if (digits !== value) return undefined;
	if (digits.length === 4) return within(Number(digits.slice(0, 2)), Number(digits.slice(2)));
	if (digits.length === 3) return within(Number(digits[0]), Number(digits.slice(1)));
	return undefined;
}

const within = (hour: number, minute: number) =>
	hour < 24 && minute < 60 ? { hour, minute } : undefined;

/** The days of a month in Monday-first weeks, with null for the blanks around it. */
export function monthCells(year: number, month: number): (Date | null)[] {
	const first = new Date(year, month, 1);
	const lead = (first.getDay() + 6) % 7;
	const days = new Date(year, month + 1, 0).getDate();
	const cells: (Date | null)[] = [
		...Array.from({ length: lead }, () => null),
		...Array.from({ length: days }, (_, index) => new Date(year, month, index + 1)),
	];
	while (cells.length % 7) cells.push(null);
	return cells;
}

export const startOfDay = (date: Date) => new Date(date.getFullYear(), date.getMonth(), date.getDate());

export const sameDay = (a: Date, b: Date) => startOfDay(a).getTime() === startOfDay(b).getTime();

/** When a snooze set for `day` at `time` ends, or why it cannot. */
export function snoozeDeadline(
	day: Date | undefined,
	time: string,
	now = new Date(),
): { until: number } | { error: string } {
	if (!day) return { error: "Pick a day." };
	const parsed = parseTime(time);
	if (!parsed) return { error: "Time looks like HH:MM." };
	const at = new Date(day.getFullYear(), day.getMonth(), day.getDate(), parsed.hour, parsed.minute);
	// A date that does not exist, such as a skipped hour at a clock change, comes back shifted.
	if (at.getHours() !== parsed.hour) return { error: "That date/time does not exist." };
	if (at.getTime() <= now.getTime()) return { error: "That time is in the past." };
	return { until: at.getTime() };
}

export const describeDeadline = (until: number) =>
	`Snooze until ${new Date(until).toLocaleString("en-GB", { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit", hour12: false }).replace(",", "")}`;
