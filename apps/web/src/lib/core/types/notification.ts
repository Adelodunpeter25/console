import {
	type NotificationEvent,
	NotificationEventSchema,
} from "../../gen/console/v1/notification_pb";
import { decode } from "./common.ts";

/** Something to tell the user about a chat, from the event bus. */
export type Notification = Pick<
	NotificationEvent,
	/** needs_attention | done | suggestions */
	"kind" | "sessionId" | "title" | "subtitle" | "body" | "items"
>;

export function notificationFrom(data: string): Notification {
	const { kind, sessionId, title, subtitle, body, items } = decode(
		NotificationEventSchema,
		JSON.parse(data),
	);
	return { kind, sessionId, title, subtitle, body, items };
}
