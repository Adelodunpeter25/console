// Port routes (/api/ports/*): list, forward and unforward.
//
// Fifth domain on the shared protobuf schema. The forward *request* keeps its
// lenient number-or-string parsing (see proto/console/v1/ports.proto).
package routes

import (
	"fmt"
	"github.com/MoeForge/moego/json"
	"strconv"

	"github.com/gofiber/fiber/v3"

	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/services"
	terminalsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/terminal"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/types"
)

func sendPortList(c fiber.Ctx, list []types.ClientPort) error {
	data, err := marshalProtoList(services.PortsToProto(list))
	if err != nil {
		return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
	}
	return c.JSON(fiber.Map{"success": true, "data": data})
}

func RegisterPortRoutes(app *fiber.App, registry *terminalsvc.PortRegistry) {
	h := app.Group("/api/ports")

	h.Get("/", func(c fiber.Ctx) error {
		return sendPortList(c, registry.List(c.Query("projectId")))
	})

	h.Post("/forward", func(c fiber.Ctx) error {
		var body struct {
			Port      any     `json:"port"`
			ProjectID *string `json:"projectId"`
		}
		if err := c.Bind().Body(&body); err != nil {
			return fail400(c, fmt.Errorf("Request body must be valid JSON."))
		}
		var port int
		switch v := body.Port.(type) {
		case float64:
			port = int(v)
		case string:
			port, _ = strconv.Atoi(v)
		}
		projectID := ""
		if body.ProjectID != nil {
			projectID = *body.ProjectID
		}
		entry, err := registry.Forward(port, projectID)
		if err != nil {
			return fail400(c, err)
		}
		raw, err := protoMarshal.Marshal(services.PortsToProto([]types.ClientPort{entry})[0])
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

	h.Delete("/:port", func(c fiber.Ctx) error {
		port, err := strconv.Atoi(c.Params("port"))
		if err != nil {
			return fail400(c, fmt.Errorf("Port must be an integer."))
		}
		if !registry.Unforward(port, c.Query("projectId")) {
			return fail400(c, fmt.Errorf("Port %d is not forwarded.", port))
		}
		raw, err := protoMarshal.Marshal(&consolev1.UnforwardPortResponse{Port: int32(port)})
		if err != nil {
			return c.Status(fiber.StatusInternalServerError).JSON(fiber.Map{"success": false, "error": "encode failed"})
		}
		return c.JSON(fiber.Map{"success": true, "data": json.RawMessage(raw)})
	})

}
