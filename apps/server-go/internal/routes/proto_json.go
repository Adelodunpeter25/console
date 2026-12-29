// Shared protojson helpers for route handlers.
package routes

import (
	"github.com/MoeForge/moego/json"

	"google.golang.org/protobuf/encoding/protojson"
	"google.golang.org/protobuf/proto"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/run"
)

var protoMarshal = protojson.MarshalOptions{}
var protoUnmarshal = protojson.UnmarshalOptions{DiscardUnknown: true}

// marshalProtoList encodes a slice of messages as a JSON array of protojson
// objects, preserving the old bare-array list shapes (e.g. favorites,
// projects) while sourcing every element from generated types.
func marshalProtoList[T proto.Message](items []T) (json.RawMessage, error) {
	return run.MarshalProtoList(items)
}
