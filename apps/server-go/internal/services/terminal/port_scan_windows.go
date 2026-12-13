//go:build windows

package terminal

import (
	"encoding/binary"
	"unsafe"

	"golang.org/x/sys/windows"
)

// Windows port scan via GetExtendedTcpTable (iphlpapi): every TCP table,
// LISTEN state only. AF_INET6 rows carry the same port position, so both
// families are merged; duplicates collapse in the caller.
func scanListeningPortsPlatform() ([]int, bool) {
	var ports []int
	seen := map[int]bool{}
	for _, family := range []uint32{2 /*AF_INET*/, 23 /*AF_INET6*/} {
		for _, cls := range []uint32{5 /*TCP_TABLE_OWNER_PID_LISTENING*/, 4 /*TCP_TABLE_OWNER_PID_ALL*/} {
			rows, ok := tcpTable(family, cls)
			if !ok {
				continue
			}
			for _, r := range rows {
				if r.state == 2 /*MIB_TCP_STATE_LISTEN*/ && r.port >= 1024 && r.port <= 65535 && !seen[r.port] {
					seen[r.port] = true
					ports = append(ports, r.port)
				}
			}
		}
	}
	return ports, len(ports) > 0
}

type tcpRow struct {
	state uint32
	port  int
}

func tcpTable(family, class uint32) ([]tcpRow, bool) {
	mod := windows.NewLazySystemDLL("iphlpapi.dll")
	proc := mod.NewProc("GetExtendedTcpTable")
	if proc.Find() != nil {
		return nil, false
	}
	// Two-pass: size query, then fill.
	var size uint32
	r1, _, _ := proc.Call(0, uintptr(unsafe.Pointer(&size)), 1, uintptr(family), uintptr(class), 0)
	if size == 0 {
		return nil, false
	}
	buf := make([]byte, size)
	r1, _, _ = proc.Call(uintptr(unsafe.Pointer(&buf[0])), uintptr(unsafe.Pointer(&size)), 0, uintptr(family), uintptr(class), 0)
	if r1 != 0 {
		return nil, false
	}
	count := binary.LittleEndian.Uint32(buf[:4])
	var rows []tcpRow
	// Row stride differs by family/class; parse the documented layouts:
	// MIB_TCPROW_OWNER_PID (v4): state(4) localAddr(4) localPort(4) remoteAddr(4) remotePort(4) pid(4) = 24
	// MIB_TCP6ROW_OWNER_PID (v6): localAddr(16) localPort(4) state(4) pid(4) remoteAddr(16) remotePort(4) = 48
	stride := 24
	if family == 23 {
		stride = 48
	}
	for i := uint32(0); i < count; i++ {
		off := 4 + int(i)*stride
		if off+stride > len(buf) {
			break
		}
		row := buf[off : off+stride]
		if family == 23 {
			// localPort network-order in bytes 16-19; state 20-23.
			portBytes := row[16:20]
			port := int(binary.BigEndian.Uint16(portBytes[2:4]))
			state := binary.LittleEndian.Uint32(row[20:24])
			rows = append(rows, tcpRow{state: state, port: port})
		} else {
			state := binary.LittleEndian.Uint32(row[0:4])
			portWord := binary.LittleEndian.Uint32(row[8:12])
			port := int(portWord & 0xFFFF)
			rows = append(rows, tcpRow{state: state, port: port})
		}
	}
	return rows, true
}
