//go:build linux || darwin

package computer

import (
	"bufio"
	"encoding/binary"
	"errors"
	"io"
	"os"
	"os/exec"
	"sync"
	"syscall"
	"time"

	"github.com/MoeForge/moego/json"
)

// The capture process writes [kind][u32 length][payload] to file descriptor 3.
const (
	captureReady     byte = iota // one byte: 1 when libvoxl can sync the clipboard
	captureFailed                // why it could not start
	captureFrame                 // wire frame
	captureClipboard             // UTF-8 text
)

const (
	captureStopWait  = 2 * time.Second
	captureInputWait = time.Second
	// Stop only queues the release of held keys and buttons.
	captureReleaseWait = 100 * time.Millisecond
)

// capture is a running capture process. libvoxl keeps its threads and buffers
// until its process exits, and ends the process itself when the X server goes
// away, so it never runs inside the server.
type capture struct {
	cmd    *exec.Cmd
	input  *os.File
	output *os.File
	exited chan struct{}

	inputMu sync.Mutex
}

func startCapture(cfg voxlConfig) (*capture, error) {
	exe, err := os.Executable()
	if err != nil {
		return nil, err
	}
	inR, inW, err := os.Pipe()
	if err != nil {
		return nil, err
	}
	defer inR.Close()
	outR, outW, err := os.Pipe()
	if err != nil {
		inW.Close()
		return nil, err
	}
	defer outW.Close()

	cmd := exec.Command(exe, CaptureCommand)
	cmd.Stdin = inR
	cmd.Stderr = os.Stderr
	cmd.ExtraFiles = []*os.File{outW}
	if err := cmd.Start(); err != nil {
		inW.Close()
		outR.Close()
		return nil, err
	}
	c := &capture{cmd: cmd, input: inW, output: outR, exited: make(chan struct{})}
	go func() {
		_ = cmd.Wait()
		close(c.exited)
	}()
	c.send(cfg)
	return c, nil
}

// read passes on the process's messages until it ends, and returns why it did.
func (c *capture) read(handle func(kind byte, data []byte)) error {
	defer c.output.Close()
	r := bufio.NewReader(c.output)
	var failed error
	for {
		var head [5]byte
		if _, err := io.ReadFull(r, head[:]); err != nil {
			break
		}
		data := make([]byte, binary.BigEndian.Uint32(head[1:]))
		if _, err := io.ReadFull(r, data); err != nil {
			break
		}
		if head[0] == captureFailed {
			failed = errors.New(string(data))
			continue
		}
		handle(head[0], data)
	}
	<-c.exited
	if failed != nil {
		return failed
	}
	return errors.New(c.cmd.ProcessState.String())
}

func (c *capture) send(v any) {
	line, err := json.Marshal(v)
	if err != nil {
		return
	}
	c.inputMu.Lock()
	defer c.inputMu.Unlock()
	_ = c.input.SetWriteDeadline(time.Now().Add(captureInputWait))
	if _, err := c.input.Write(append(line, '\n')); err != nil && !errors.Is(err, os.ErrClosed) {
		_ = c.cmd.Process.Kill()
	}
}

// close lets the process release held keys and buttons before it ends.
func (c *capture) close() {
	_ = c.input.Close()
	select {
	case <-c.exited:
	case <-time.After(captureStopWait):
		_ = c.cmd.Process.Kill()
		<-c.exited
	}
}

// RunCapture is the capture process: libvoxl with its messages on file
// descriptor 3 and its config, then viewer input, as JSON lines on stdin. It
// returns when stdin closes, so it never outlives the server.
func RunCapture() error {
	syscall.CloseOnExec(3)
	output := os.NewFile(3, "capture")
	var (
		mu  sync.Mutex
		buf []byte
	)
	write := func(kind byte, data []byte) error {
		mu.Lock()
		defer mu.Unlock()
		buf = append(buf[:0], kind)
		buf = binary.BigEndian.AppendUint32(buf, uint32(len(data)))
		buf = append(buf, data...)
		_, err := output.Write(buf)
		return err
	}

	input := json.NewDecoder(os.Stdin)
	var cfg voxlConfig
	if err := input.Decode(&cfg); err != nil {
		return err
	}
	session, err := newVoxlSession(cfg)
	if err != nil {
		return write(captureFailed, []byte(err.Error()))
	}

	ready := []byte{0}
	if voxlClipboardSupported {
		ready[0] = 1
	}
	if err := write(captureReady, ready); err != nil {
		return err
	}
	err = session.Start(func(kind uint32, data []byte) {
		if kind == voxlKindBinary {
			_ = write(captureFrame, data)
		}
	}, func(text string) {
		_ = write(captureClipboard, []byte(text))
	})
	if err != nil {
		return write(captureFailed, []byte(err.Error()))
	}

	for {
		var in Input
		if err := input.Decode(&in); err != nil {
			err = session.Stop()
			time.Sleep(captureReleaseWait)
			return err
		}
		switch in.Type {
		case "mouse":
			_ = session.SendMouse(in.X, in.Y, in.Mask, in.Wheel)
		case "key":
			_ = session.SendKey(in.Keysym, in.Down)
		case "resize":
			if in.Width > 0 && in.Height > 0 {
				_ = session.Resize(in.Width, in.Height)
			}
		case "clipboard":
			_ = session.SetClipboard(in.Text)
		}
	}
}
