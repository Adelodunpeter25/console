package mcp

import (
	"fmt"
)

// ConfigFromArgs builds a validated ServerConfig from the model's arguments.
// When prev is set, absent keys keep the stored value (update); when it is
// nil, transport plus url or command are required (add). Secrets are never
// accepted here: the model cannot pass tokens, only an auth type whose
// credential is managed through Settings or the OAuth sign-in flow.
func ConfigFromArgs(args map[string]any, prev *ServerConfig) (*ServerConfig, error) {
	cfg := &ServerConfig{Enabled: true}
	if prev != nil {
		cfg = &ServerConfig{
			ID: prev.ID, Label: prev.Label, Transport: prev.Transport,
			URL: prev.URL, Command: prev.Command, Args: prev.Args, Env: prev.Env,
			Auth: prev.Auth, TierOverrides: prev.TierOverrides, Enabled: prev.Enabled, KeepAlive: prev.KeepAlive,
		}
	} else {
		id, err := stringArg(args, "id")
		if err != nil {
			return nil, err
		}
		cfg.ID = id
		transport, err := stringArg(args, "transport")
		if err != nil {
			return nil, err
		}
		cfg.Transport = transport
	}
	if label, err := optionalString(args, "label"); err != nil {
		return nil, err
	} else if label != "" {
		cfg.Label = label
	} else if prev == nil && cfg.Label == "" {
		cfg.Label = cfg.ID
	}
	if value, present := args["url"]; present {
		text, ok := value.(string)
		if !ok {
			return nil, fmt.Errorf("url must be a string, got %v", value)
		}
		cfg.URL = text
	}
	if value, present := args["command"]; present {
		text, ok := value.(string)
		if !ok {
			return nil, fmt.Errorf("command must be a string, got %v", value)
		}
		cfg.Command = text
	}
	if value, present := args["args"]; present {
		list, err := stringListArg(value, "args")
		if err != nil {
			return nil, err
		}
		cfg.Args = list
	}
	if value, present := args["env"]; present {
		obj, ok := value.(map[string]any)
		if !ok {
			return nil, fmt.Errorf("env must be an object of strings, got %v", value)
		}
		env := EnvMap{}
		for k, v := range obj {
			text, ok := v.(string)
			if !ok {
				return nil, fmt.Errorf("env.%s must be a string, got %v", k, v)
			}
			env[k] = text
		}
		cfg.Env = env
	}
	if value, present := args["auth"]; present {
		text, _ := value.(string)
		switch text {
		case "", AuthNone:
			cfg.Auth = nil
		case AuthStatic, AuthOAuth2:
			cfg.Auth = &AuthConfig{Type: text, TokenRef: cfg.ID}
		default:
			return nil, fmt.Errorf("auth must be %q, %q or %q; tokens themselves are managed in Settings → MCP", AuthNone, AuthStatic, AuthOAuth2)
		}
	}
	if value, present := args["tier_overrides"]; present {
		obj, ok := value.(map[string]any)
		if !ok {
			return nil, fmt.Errorf("tier_overrides must be an object mapping tool names to tiers, got %v", value)
		}
		overrides := map[string]string{}
		for k, v := range obj {
			text, ok := v.(string)
			if !ok {
				return nil, fmt.Errorf("tier_overrides[%s] must be a string, got %v", k, v)
			}
			overrides[k] = text
		}
		cfg.TierOverrides = overrides
	}
	if value, present := args["enabled"]; present {
		enabled, ok := value.(bool)
		if !ok {
			return nil, fmt.Errorf("enabled must be true or false, got %v", value)
		}
		cfg.Enabled = enabled
	}
	if value, present := args["keep_alive"]; present {
		keepAlive, ok := value.(bool)
		if !ok {
			return nil, fmt.Errorf("keep_alive must be true or false, got %v", value)
		}
		cfg.KeepAlive = keepAlive
	}
	if err := ValidateServer(*cfg); err != nil {
		return nil, err
	}
	return cfg, nil
}

func stringArg(args map[string]any, name string) (string, error) {
	value, ok := args[name].(string)
	if !ok || value == "" {
		return "", fmt.Errorf("%s is required", name)
	}
	return value, nil
}

func optionalString(args map[string]any, name string) (string, error) {
	value, present := args[name]
	if !present {
		return "", nil
	}
	text, ok := value.(string)
	if !ok {
		return "", fmt.Errorf("%s must be a string, got %v", name, value)
	}
	return text, nil
}

func stringListArg(value any, name string) ([]string, error) {
	list, ok := value.([]any)
	if !ok {
		return nil, fmt.Errorf("%s must be an array of strings, got %v", name, value)
	}
	out := make([]string, 0, len(list))
	for _, item := range list {
		text, ok := item.(string)
		if !ok {
			return nil, fmt.Errorf("%s must be an array of strings, got element %v", name, item)
		}
		out = append(out, text)
	}
	return out, nil
}
