// Tool registry: lookup + provider-facing definitions.
package tools

import (
	"fmt"
	"slices"
	"sort"
	"sync"
)

// Registry holds the tools available to one run. Tools may be added
// mid-run (lazy groups such as MCP servers); added tools are listed after
// the base set in insertion order so the earlier tool-list prefix stays
// byte-identical and the provider's prompt cache is not disturbed.
type Registry struct {
	mu    sync.RWMutex
	tools map[string]Tool
	added []string
}

func NewRegistry(tools ...Tool) *Registry {
	r := &Registry{tools: make(map[string]Tool, len(tools))}
	for _, t := range tools {
		r.tools[t.Name()] = t
	}
	return r
}

// Add registers tools after construction. Existing names are left untouched.
func (r *Registry) Add(tools ...Tool) {
	r.mu.Lock()
	defer r.mu.Unlock()
	for _, t := range tools {
		if _, exists := r.tools[t.Name()]; exists {
			continue
		}
		r.tools[t.Name()] = t
		r.added = append(r.added, t.Name())
	}
}

// Replace swaps in a tool of the same name, keeping its position, or adds it
// when absent. Used to rebind a tool to the current run after the registry is
// built.
func (r *Registry) Replace(t Tool) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if _, exists := r.tools[t.Name()]; !exists {
		r.tools[t.Name()] = t
		r.added = append(r.added, t.Name())
		return
	}
	r.tools[t.Name()] = t
}

func (r *Registry) Get(name string) (Tool, error) {
	r.mu.RLock()
	defer r.mu.RUnlock()
	if t, ok := r.tools[name]; ok {
		return t, nil
	}
	if canon := CanonicalName(name); canon != name {
		if t, ok := r.tools[canon]; ok {
			return t, nil
		}
	}
	for _, alias := range AliasesFor(name) {
		if t, ok := r.tools[alias]; ok {
			return t, nil
		}
	}
	return nil, NewToolError("Unknown tool: %s", name)
}

func (r *Registry) Names() []string {
	r.mu.RLock()
	defer r.mu.RUnlock()
	names := make([]string, 0, len(r.tools))
	for name := range r.tools {
		names = append(names, name)
	}
	sort.Strings(names)
	return names
}

// Tools returns every registered tool in Definitions order (base tools by
// name, then lazily added tools in insertion order).
func (r *Registry) Tools() []Tool {
	r.mu.RLock()
	defer r.mu.RUnlock()
	isAdded := make(map[string]bool, len(r.added))
	for _, name := range r.added {
		isAdded[name] = true
	}
	base := make([]string, 0, len(r.tools))
	for name := range r.tools {
		if !isAdded[name] {
			base = append(base, name)
		}
	}
	sort.Strings(base)
	out := make([]Tool, 0, len(r.tools))
	for _, name := range append(base, r.added...) {
		out = append(out, r.tools[name])
	}
	return out
}

// Definition is the provider-facing tool descriptor.
type Definition struct {
	Name        string         `json:"name"`
	Description string         `json:"description"`
	InputSchema map[string]any `json:"input_schema"`
}

// Definitions renders every tool for provider tool lists: base tools in
// name order, then lazily added tools in the order they were added.
func (r *Registry) Definitions() []Definition {
	return r.definitions(func(string) bool { return true })
}

// DefinitionsOf is Definitions for the named tools only, so a run that offers
// a few does not build the schema of every loaded one on each step.
func (r *Registry) DefinitionsOf(names ...string) []Definition {
	return r.definitions(func(name string) bool { return slices.Contains(names, name) })
}

func (r *Registry) definitions(want func(string) bool) []Definition {
	r.mu.RLock()
	defer r.mu.RUnlock()
	isAdded := map[string]bool{}
	var added []string
	for _, name := range r.added {
		if want(name) {
			isAdded[name] = true
			added = append(added, name)
		}
	}
	var names []string
	for name := range r.tools {
		if want(name) && !isAdded[name] {
			names = append(names, name)
		}
	}
	sort.Strings(names)
	names = append(names, added...)
	out := make([]Definition, 0, len(names))
	for _, name := range names {
		t := r.tools[name]
		schema, err := SchemaMap(t)
		if err != nil {
			panic(fmt.Sprintf("tool %s: invalid schema: %v", name, err))
		}
		out = append(out, Definition{Name: t.Name(), Description: t.Description(), InputSchema: schema})
	}
	return out
}
