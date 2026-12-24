package tools

import (
	"context"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/utils"
)

type handoffInput struct {
	Reason string `json:"reason" jsonschema:"required,description=What the user needs to do, such as sign in or solve a captcha"`
}

// NewBrowserHandoffTool asks the user to take over the agent's browser and
// waits. It rides the question card, so the user is notified like any other
// question. release gives the agent its browser back, whatever the outcome.
func NewBrowserHandoffTool(handler AskHandler, hasPage func() bool, release func()) Tool {
	return NewTool("browserHandoff",
		"Hand the built-in browser to the user for a step only they can do (login, two-factor code, captcha, consent) and wait until they finish. Open the page first. Never ask for their password in chat. Look at the page again afterwards.",
		TierRead,
		func(ctx context.Context, in handoffInput) (any, error) {
			if in.Reason == "" {
				return nil, NewToolError("reason is required")
			}
			if !hasPage() {
				return nil, NewToolError("open the page in the browser first")
			}
			defer release()
			answer, err := handler(ctx, AskQuestionRequest{
				RequestID: utils.RandomID(),
				Question:  "Take over the browser: " + in.Reason,
				Options:   []string{"Done", "I can't do this"},
				Skippable: true,
			})
			if err != nil {
				return nil, err
			}
			return textResult(answer.format()), nil
		})
}
