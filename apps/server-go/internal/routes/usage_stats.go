// Token usage stats route (/api/usage/stats?days=7|30|90&tzOffset=<minutes east of UTC>).
package routes

import (
	"errors"

	"github.com/MoeForge/moego/json"
	"github.com/gofiber/fiber/v3"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/usagestats"
)

func totalsToProto(t usagestats.Totals) *consolev1.UsageTotals {
	return &consolev1.UsageTotals{
		Runs: int32(t.Runs), Turns: int32(t.Turns), Input: t.Input, CacheRead: t.CacheRead,
		CacheWrite: t.CacheWrite, Output: t.Output, Processed: t.Processed, HitRate: t.HitRate,
		ColdMisses: int32(t.ColdMisses), MissTurns: int32(t.MissTurns),
	}
}

func bucketsToProto(list []usagestats.Bucket) []*consolev1.UsageBucket {
	out := make([]*consolev1.UsageBucket, 0, len(list))
	for _, b := range list {
		out = append(out, &consolev1.UsageBucket{Key: b.Key, Totals: totalsToProto(b.Totals), Share: b.Share})
	}
	return out
}

func usageStatsToProto(s usagestats.Summary) *consolev1.UsageStats {
	return &consolev1.UsageStats{
		Days: int32(s.Days), From: s.From, To: s.To, Totals: totalsToProto(s.Totals),
		Daily: bucketsToProto(s.Daily), Models: bucketsToProto(s.Models),
		Providers: bucketsToProto(s.Providers), Sessions: bucketsToProto(s.Sessions),
	}
}

func RegisterUsageStatsRoutes(app *fiber.App, svc *usagestats.Service) {
	app.Get("/api/usage/stats", func(c fiber.Ctx) error {
		days := fiber.Query[int](c, "days", 30)
		if days < 1 || days > 365 {
			return fail400(c, errors.New("days must be between 1 and 365"))
		}
		// Minutes east of UTC; bounded to real-world zones.
		offset := fiber.Query[int](c, "tzOffset", 0)
		if offset < -14*60 || offset > 14*60 {
			return fail400(c, errors.New("tzOffset must be between -840 and 840 minutes"))
		}
		sum, err := svc.Summary(days, offset)
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": err.Error()})
		}
		raw, err := protoMarshal.Marshal(usageStatsToProto(sum))
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})
}
