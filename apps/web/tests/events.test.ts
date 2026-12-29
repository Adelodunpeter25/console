import { fromJson } from "@bufbuild/protobuf";
import { expect, test } from "vitest";
import { BusEventSchema, BusResetSchema } from "../src/lib/gen/console/v1/bus_pb";
import { fixture } from "./fixture.ts";

test("decodes the golden bus event", () => {
	const event = fromJson(BusEventSchema, fixture("events/event.json"));
	expect(event.seq).toBe(1042n);
	expect(event.entity).toBe("session");
	expect(event.version).toBe(1754300000123n);
	expect(event.origin).toBe("dev_desktop");
	expect(JSON.parse(event.data ?? "")).toEqual({ title: "Fix login" });
});

test("leaves absent bus event fields unset", () => {
	const event = fromJson(BusEventSchema, fixture("events/event_created.json"));
	expect(event.op).toBe("created");
	expect(event.origin).toBeUndefined();
	expect(event.data).toBeUndefined();
});

test("decodes the golden bus reset", () => {
	expect(fromJson(BusResetSchema, fixture("events/reset.json")).seq).toBe(77n);
});
