package types

type ProjectInfo struct {
	ID        string `json:"id"`
	Name      string `json:"name"`
	Path      string `json:"path"`
	CreatedAt int64  `json:"createdAt"`
	UpdatedAt int64  `json:"updatedAt"`
	// ProjectKey joins one repository across servers; see projects.ProjectKey.
	ProjectKey string `json:"projectKey,omitempty"`
}
