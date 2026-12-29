package jskernel

import "strings"

// literalFill marks literals in masked code; it cannot occur in source text
// that compiles.
const literalFill = 0x01

// trackAwaits compiles in what a script needs to be followed across its awaits:
// "await x" becomes "__resumed(await __awaited(x))", and "for await (a of b)"
// loops over "__eachOf(b)". Callbacks are followed too: ".then(f)" becomes
// ".then(...__carried(f))", and the same for catch and finally. No line moves. complete is false when it could not
// make out one of them, which then stays as it was.
func trackAwaits(code string) (tracked string, complete bool) {
	s := operandScanner{code: code, masked: maskCode(code, literalFill)}
	opens, closes := map[int]string{}, map[int]string{}
	wrap := func(start, end int, name string) {
		opens[start] += name + "("
		closes[end] += ")"
	}
	complete = true
	for at := 0; at < len(code); at++ {
		if from, to, follow := s.callbacks(at); !follow {
			complete = false
		} else if from < to {
			wrap(from, to, "...__carried")
		}
		if !strings.HasPrefix(s.masked[at:], "await") || at > 0 && identByte(s.masked[at-1]) {
			continue
		}
		after := at + len("await")
		if after < len(code) && identByte(s.masked[after]) {
			continue
		}
		before := strings.TrimRight(s.masked[:at], " \t\r\n")
		if strings.HasSuffix(before, ".") && !strings.HasSuffix(before, "...") {
			continue
		}
		start := s.space(after)
		if start < len(code) && (s.masked[start] == ':' || s.masked[start] == '=') {
			continue // a name, not an await
		}
		if word := strings.TrimSuffix(before, "for"); word != before && (word == "" || !identByte(word[len(word)-1])) {
			from, to := s.loopSource(start)
			if from == 0 {
				complete = false
				continue
			}
			wrap(from, to, "__eachOf")
			continue
		}
		end := s.operand(start)
		if end <= start {
			complete = false
			continue
		}
		wrap(at, end, "__resumed")
		wrap(start, end, "__awaited")
	}
	if len(opens) == 0 {
		return code, complete
	}
	var b strings.Builder
	for at := 0; at <= len(code); at++ {
		b.WriteString(closes[at])
		b.WriteString(opens[at])
		if at < len(code) {
			b.WriteByte(code[at])
		}
	}
	return b.String(), complete
}

func identByte(c byte) bool {
	return c == '_' || c == '$' || c >= '0' && c <= '9' || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= 128
}

type operandScanner struct{ code, masked string }

// callbacks finds what is handed to the then, catch or finally whose dot or
// bracket is at at. follow is false when the method is used in a way that hides
// its callbacks, such as p.then.call(p, f) or p["then"](f).
func (s operandScanner) callbacks(at int) (from, to int, follow bool) {
	if s.masked[at] == '[' {
		start := s.space(at + 1)
		if start >= len(s.code) || s.masked[start] != literalFill {
			return 0, 0, true
		}
		end := s.literal(start)
		return 0, 0, end < start+2 || !callbackMethod(s.code[start+1:end-1])
	}
	if s.masked[at] != '.' || at > 0 && s.masked[at-1] == '.' {
		return 0, 0, true
	}
	start := s.space(at + 1)
	end := s.word(start)
	if !callbackMethod(s.masked[start:end]) {
		return 0, 0, true
	}
	if end = s.space(end); strings.HasPrefix(s.masked[end:], "?.") {
		end = s.space(end + 2)
	}
	if end >= len(s.masked) || s.masked[end] != '(' {
		return 0, 0, end >= len(s.masked) || strings.IndexByte(".[", s.masked[end]) < 0
	}
	if to = s.brackets(end); to == 0 {
		return 0, 0, false
	}
	return s.space(end + 1), to - 1, true
}

func callbackMethod(name string) bool {
	return name == "then" || name == "catch" || name == "finally"
}

func (s operandScanner) space(at int) int {
	for at < len(s.masked) && strings.IndexByte(" \t\r\n", s.masked[at]) >= 0 {
		at++
	}
	return at
}

func (s operandScanner) word(at int) int {
	for at < len(s.masked) && identByte(s.masked[at]) {
		at++
	}
	return at
}

// loopSource finds what the for await loop with its parentheses at at runs over.
func (s operandScanner) loopSource(at int) (from, to int) {
	end := s.brackets(at)
	if end == 0 {
		return 0, 0
	}
	for at++; at < end-1; {
		switch c := s.masked[at]; {
		case c == literalFill:
			if at = s.literal(at); at == 0 {
				return 0, 0
			}
		case c == '(' || c == '[' || c == '{':
			if at = s.brackets(at); at == 0 {
				return 0, 0
			}
		case identByte(c):
			next := s.word(at)
			if s.masked[at:next] == "of" {
				return s.space(next), end - 1
			}
			at = next
		default:
			at++
		}
	}
	return 0, 0
}

// operand returns the end of the unary expression at at, or 0.
func (s operandScanner) operand(at int) int {
	for {
		at = s.space(at)
		if at >= len(s.masked) {
			return 0
		}
		if strings.IndexByte("!~+-", s.masked[at]) >= 0 {
			at++
			continue
		}
		end := s.word(at)
		switch s.masked[at:end] {
		case "await", "new", "typeof", "void", "delete":
			at = end
			continue
		}
		break
	}
	end := s.word(at)
	switch {
	case s.masked[at] == literalFill:
		end = s.literal(at)
	case strings.IndexByte("([{", s.masked[at]) >= 0:
		end = s.brackets(at)
	case end == at:
		return 0
	case s.masked[at:end] == "async" || s.masked[at:end] == "function" || s.masked[at:end] == "class":
		for end > 0 && end < len(s.masked) && s.masked[end] != '{' {
			if s.masked[end] == '(' {
				end = s.brackets(end)
				continue
			}
			end++
		}
		end = s.brackets(end)
	}
	for end > 0 {
		next := s.space(end)
		if next >= len(s.masked) {
			break
		}
		rest := s.masked[next:]
		switch {
		case strings.HasPrefix(rest, "?.") && !(len(rest) > 2 && rest[2] >= '0' && rest[2] <= '9'):
			next = s.space(next + 2)
			if word := s.word(next); word > next {
				end = word
			} else {
				end = s.brackets(next)
			}
		case rest[0] == '.':
			next = s.space(next + 1)
			if next < len(s.masked) && s.masked[next] == '#' {
				next++
			}
			word := s.word(next)
			if word == next && !(at < end && s.masked[at] >= '0' && s.masked[at] <= '9') {
				return 0
			}
			end = word
		case rest[0] == '(' || rest[0] == '[':
			end = s.brackets(next)
		case rest[0] == literalFill && s.code[next] == '`':
			end = s.literal(next)
		default:
			return end
		}
	}
	return end
}

// brackets returns the end of the bracketed part at at, or 0.
func (s operandScanner) brackets(at int) int {
	if at >= len(s.masked) || strings.IndexByte("([{", s.masked[at]) < 0 {
		return 0
	}
	for depth := 0; at < len(s.masked); {
		switch s.masked[at] {
		case '(', '[', '{':
			depth++
		case ')', ']', '}':
			if depth--; depth == 0 {
				return at + 1
			}
		case literalFill:
			if at = s.literal(at); at == 0 {
				return 0
			}
			continue
		}
		at++
	}
	return 0
}

// literal returns the end of the string, template or regular expression at at,
// or 0.
func (s operandScanner) literal(at int) int {
	quote := s.code[at]
	if quote == '/' {
		for at < len(s.masked) && s.masked[at] == literalFill {
			at++
		}
		return at
	}
	if quote != '`' && quote != '"' && quote != '\'' {
		return 0
	}
	for at++; at < len(s.code); at++ {
		switch {
		case s.code[at] == '\\':
			at++
		case s.code[at] == quote:
			return at + 1
		case quote == '`' && strings.HasPrefix(s.code[at:], "${"):
			// The braces of a substitution are masked, so its end is the first
			// masked brace outside a nested literal.
			for at += 2; at < len(s.code) && !(s.masked[at] == literalFill && s.code[at] == '}'); {
				if s.masked[at] == literalFill {
					if at = s.literal(at); at == 0 {
						return 0
					}
					continue
				}
				at++
			}
		}
	}
	return 0
}
