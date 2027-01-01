package console

import "fmt"

const maxAutoSettleDays = 365

// withFamilyOptions adds what a session may ask for the ones it starts.
func withFamilyOptions(defs []methodDef) {
	for i := range defs {
		if defs[i].name == "session.prompt" {
			defs[i].args["report"] = boolean(false, "between pilots: false when no answer is needed; otherwise its reply comes back by itself")
		}
		if defs[i].name == "session.abort" {
			defs[i].description = "Stop a session's active run, as the user's Stop does. Sessions it started keep running, and prompts queued there run next: call session.clear_queue first to discard them."
		}
		if defs[i].name != "session.create" {
			continue
		}
		defs[i].args["auto_settle_days"] = integer(false, "settle the session by itself after this many days without activity (1 to 365), as if the user did; left out, it never settles by itself")
	}
}

func autoSettleDays(args map[string]any) (int, error) {
	days, given, err := optionalInt(args, "auto_settle_days")
	if err == nil && given && (days < 1 || days > maxAutoSettleDays) {
		err = fmt.Errorf("auto_settle_days must be between 1 and %d, got %d", maxAutoSettleDays, days)
	}
	return days, err
}
