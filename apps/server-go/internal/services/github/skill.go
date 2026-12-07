package github

import _ "embed"

//go:embed SKILL.md
var skillMarkdown string

func SkillText() string { return skillMarkdown }
