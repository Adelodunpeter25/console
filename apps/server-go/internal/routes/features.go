package routes

import (
	"errors"

	"github.com/gofiber/fiber/v3"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/agent/loop"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/claude"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/remote"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services/session"
)

// feature is one row of the apps' Experimental page. The apps show whatever is
// listed here, so a new one needs no change to them.
type feature struct {
	id, name, description string
	on                    func() bool
	// set saves the choice. Turning a feature off also stops what it has running.
	set func(on bool) error
}

func experimentalFeatures(remotes *remote.Service) []feature {
	list := []feature{
		{
			id:          claude.WarmingFeature,
			name:        "Claude cache warming",
			description: "Keeps the prompt cache of a long Claude chat ready while you are away.",
			on:          claude.WarmingEnabled,
			set:         claude.SetWarming,
		},
		{
			id:          loop.WarmingFeature,
			name:        "Codex and OpenCode cache warming",
			description: "Keeps the prompt cache of a long Codex or OpenCode chat ready while you are away.",
			on:          loop.CacheWarmingEnabled,
			set:         loop.SetCacheWarming,
		},
		{
			id:          session.PilotFeature,
			name:        "Pilot",
			description: "A Pilot chat splits work over sessions it starts and tells you what came of it. The apps have no button for it yet.",
			on:          session.PilotEnabled,
			set:         session.SetPilot,
		},
	}
	if remotes == nil {
		return list
	}
	return append([]feature{{
		id:          remote.Feature,
		name:        "Multi-server",
		description: "Lets chats here work on your other servers. Each server's page sets who may work on it.",
		on:          remotes.On,
		set:         remotes.SetOn,
	}}, list...)
}

// RegisterFeatureRoutes lists the experimental features and turns them on and
// off without a restart.
func RegisterFeatureRoutes(app *fiber.App, remotes *remote.Service) {
	features := experimentalFeatures(remotes)
	send := func(c fiber.Ctx) error {
		rows := make([]fiber.Map, len(features))
		for i, f := range features {
			rows[i] = fiber.Map{"id": f.id, "name": f.name, "description": f.description, "enabled": f.on()}
		}
		return c.JSON(fiber.Map{"features": rows})
	}
	fail := func(c fiber.Ctx, status int, err error) error {
		return c.Status(status).JSON(fiber.Map{"success": false, "error": err.Error()})
	}
	app.Get("/api/features", send)
	app.Put("/api/features", func(c fiber.Ctx) error {
		var change struct {
			ID      string `json:"id"`
			Enabled *bool  `json:"enabled"`
		}
		if err := c.Bind().Body(&change); err != nil || change.Enabled == nil {
			return fail(c, fiber.StatusBadRequest, errors.New("request body must be a JSON object such as {\"id\": \"remoteServers\", \"enabled\": true}"))
		}
		for _, f := range features {
			if f.id != change.ID {
				continue
			}
			if err := f.set(*change.Enabled); err != nil {
				return fail(c, fiber.StatusInternalServerError, err)
			}
			return send(c)
		}
		return fail(c, fiber.StatusBadRequest, errors.New("this server has no feature called "+change.ID))
	})
}
