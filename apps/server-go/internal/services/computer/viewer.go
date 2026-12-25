package computer

// CaptureCommand is the argument that turns the console binary into the
// desktop capture process (see RunCapture).
const CaptureCommand = "computer-capture"

// Input is one viewer message: pointer, key, resize, clipboard, or a request
// for a new key frame.
type Input struct {
	Type   string `json:"type"`
	X      int32  `json:"x,omitempty"`
	Y      int32  `json:"y,omitempty"`
	Mask   uint32 `json:"mask,omitempty"`
	Wheel  int32  `json:"wheel,omitempty"`
	Keysym uint32 `json:"keysym,omitempty"`
	Down   bool   `json:"down,omitempty"`
	Width  uint32 `json:"width,omitempty"`
	Height uint32 `json:"height,omitempty"`
	Text   string `json:"text,omitempty"`
}

// Message is a raw wire frame (16-byte header + H.264), or clipboard text when
// Frame is nil.
type Message struct {
	Frame     []byte
	Clipboard string
}

// Viewer is one connected client of the shared capture. Done closes when it
// left or the capture ended.
type Viewer struct {
	Messages chan Message
	Done     chan struct{}
	svc      *Service
	needKey  bool
}
