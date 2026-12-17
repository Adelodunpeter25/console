package cfrelay

import (
	"crypto/hmac"
	"crypto/sha256"
	"encoding/hex"
	"strconv"
)

// PortTag is the path segment that addresses one forwarded port through the
// relay. It is keyed by the tunnel token, so only this server can mint it.
func PortTag(token string, port int) string {
	mac := hmac.New(sha256.New, []byte(token))
	mac.Write([]byte(strconv.Itoa(port)))
	return "p-" + hex.EncodeToString(mac.Sum(nil)[:4])
}
