// Pull-request service. GitHub only in v1.
// Owns the token (loaded per call, never cached, never returned), one 30s
// response cache with in-flight de-duplication shaped like
// providers/usage/service.go, and the UNKNOWN-mergeability retry. The
// presentation fields it computes live in pull_requests_presentation.go;
// repo resolution in pull_requests_repo.go.
package pullrequest

import (
	"context"
	"errors"
	"fmt"
	"strconv"
	"strings"
	"sync"
	"time"

	"golang.org/x/sync/errgroup"

	"github.com/Adelodunpeter25/console/apps/server-go/internal/db"
	consolev1 "github.com/Adelodunpeter25/console/apps/server-go/internal/gen/console/v1"
	"github.com/Adelodunpeter25/console/apps/server-go/internal/providers/github"
	diffsvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/diff"
	fssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/fs"
	projectssvc "github.com/Adelodunpeter25/console/apps/server-go/internal/services/projects"
)

// prCacheTTL is the short server cache for GitHub reads. A write
// invalidates the affected PR and the lists.
const prCacheTTL = 30 * time.Second

// mergeMethodsTTL is longer than prCacheTTL: which merge methods a repository
// allows is a setting, not activity, and it used to cost one extra GitHub round
// trip on every detail read.
var mergeMethodsTTL = 10 * time.Minute

type prCacheEntry struct {
	value     any
	fetchedAt time.Time
	ttl       time.Duration
}

type prCall struct {
	done  chan struct{}
	value any
	err   error
}

// Service serves pull-request reads and writes to the HTTP routes and the
// github.pr.* agent methods, which call the same service.
type Service struct {
	projects *projectssvc.ProjectService
	database *db.DB

	mu        sync.Mutex
	cache     map[string]prCacheEntry
	inflight  map[string]*prCall
	fileIndex map[string]*fileIndexEntry

	// RetryDelay is how long to wait before the single re-read when GitHub
	// still reports mergeability as UNKNOWN. One second in production; tests
	// shorten it.
	RetryDelay time.Duration

	// OnLinked runs after a session newly links a PR, so the repo's webhook
	// can be registered. Set before the server starts serving.
	OnLinked func(owner, repo string)

	// BaseURL resolves the server's public URL for repo webhooks.
	BaseURL func() string

	// Wake prompts a session; set by the run service for delayed wakes.
	Wake func(Wake)

	syncedHooks sync.Map
	hookMu      sync.Mutex
	commentMu   sync.Mutex
	comments    map[string]*commentBatch
}

func NewService(projects *projectssvc.ProjectService, database *db.DB) *Service {
	return &Service{
		projects:   projects,
		database:   database,
		cache:      map[string]prCacheEntry{},
		inflight:   map[string]*prCall{},
		fileIndex:  map[string]*fileIndexEntry{},
		RetryDelay: time.Second,
	}
}

// List returns trimmed PR rows. scope is mine | review | repo; repo requires
// project_id and resolves it to the project's origin remote.
// cursor is empty for the first page, else the previous page's cursor.
func (s *Service) List(ctx context.Context, scope, state, projectID, draft, head, base, author, cursor string) (*consolev1.PullRequestListResponse, error) {
	var owner, repo string
	switch scope {
	case "mine", "review":
	case "repo":
		var err error
		if owner, repo, err = s.ResolveRepo(projectID); err != nil {
			return nil, err
		}
	default:
		return nil, errors.New("scope must be one of mine, review, repo.")
	}
	return s.list(ctx, scope, state, projectID, draft, head, base, author, owner, repo, cursor)
}

// ListRepo is List for a repository that is not one of the projects here.
func (s *Service) ListRepo(ctx context.Context, owner, repo, state, draft, head, base, author, cursor string) (*consolev1.PullRequestListResponse, error) {
	return s.list(ctx, "repo", state, "", draft, head, base, author, owner, repo, cursor)
}

func (s *Service) list(ctx context.Context, scope, state, projectID, draft, head, base, author, owner, repo, cursor string) (*consolev1.PullRequestListResponse, error) {
	value, err := s.cachedAny(prListKey(scope, state, draft, head, base, author, projectID, owner+"/"+repo, cursor), func() (any, error) {
		return s.listUncached(ctx, scope, state, draft, head, base, author, owner, repo, cursor)
	})
	if err != nil {
		return nil, err
	}
	return value.(*consolev1.PullRequestListResponse), nil
}

func (s *Service) listUncached(ctx context.Context, scope, state, draft, head, base, author, owner, repo, cursor string) (*consolev1.PullRequestListResponse, error) {
	token, err := prToken()
	if err != nil {
		return nil, err
	}
	var page github.ListPage
	switch scope {
	case "mine":
		page, err = github.ListMine(ctx, token, state, draft, head, base, author, cursor)
	case "review":
		page, err = github.ListReviewRequested(ctx, token, state, draft, head, base, author, cursor)
	case "repo":
		page, err = github.ListRepo(ctx, token, owner, repo, state, draft, head, base, author, cursor)
	}
	if err != nil {
		return nil, err
	}
	out := prListToProto(page.Rows)
	out.HasMore = page.HasMore
	if page.HasMore {
		out.Cursor = page.Cursor
	}
	return out, nil
}

// Detail reads one PR: summary fields, body, checks, reviews, comments, and
// merge readiness. GitHub computes mergeability lazily — the first read
// after a push can come back UNKNOWN — so a checking result is re-read once
// after a short delay and otherwise reported as checking, never mergeable.
func (s *Service) Detail(ctx context.Context, owner, repo string, number uint32) (*consolev1.PullRequestDetail, error) {
	key := fmt.Sprintf("detail|%s/%s|%d", owner, repo, number)
	value, err := s.cachedAny(key, func() (any, error) {
		return s.detailUncached(ctx, owner, repo, number)
	})
	if err != nil {
		return nil, err
	}
	return value.(*consolev1.PullRequestDetail), nil
}

func (s *Service) detailUncached(ctx context.Context, owner, repo string, number uint32) (*consolev1.PullRequestDetail, error) {
	token, err := prToken()
	if err != nil {
		return nil, err
	}
	// The two reads are independent, so they run together: a detail used to
	// wait for the PR and then, one round trip later, for the repo settings.
	var (
		detail  *github.DetailData
		methods []string
	)
	group, groupCtx := errgroup.WithContext(ctx)
	group.Go(func() (err error) {
		detail, err = github.FetchPRDetail(groupCtx, token, owner, repo, number)
		return err
	})
	group.Go(func() (err error) {
		methods, err = s.mergeMethods(groupCtx, token, owner, repo)
		return err
	})
	if err := group.Wait(); err != nil {
		return nil, err
	}

	// Mergeability is computed lazily by GitHub: UNKNOWN right after a push.
	// Re-read once, then report checking rather than guessing.
	// A merged or closed PR stays UNKNOWN, so there is nothing to wait for.
	if detail.Mergeable == "UNKNOWN" && detail.Summary.State == "open" {
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-time.After(s.RetryDelay):
		}
		reread, err := github.FetchPRDetail(ctx, token, owner, repo, number)
		if err == nil && reread.Mergeable != "UNKNOWN" {
			detail = reread
		}
	}
	return prDetailToProto(detail, methods), nil
}

// mergeMethods is a repository's allowed merge methods, cached far longer than
// a PR read because it only changes when someone edits the repo settings.
func (s *Service) mergeMethods(ctx context.Context, token, owner, repo string) ([]string, error) {
	value, err := s.cachedAnyTTL("methods|"+owner+"/"+repo, mergeMethodsTTL, func() (any, error) {
		return github.FetchAllowedMergeMethods(ctx, token, owner, repo)
	})
	if err != nil {
		return nil, err
	}
	return value.([]string), nil
}

// prIsChecking reports whether a cached value is an interim "checking"
// detail: GitHub has not computed mergeability yet, so it must not be
// cached — the next read should get the verdict instead.
func prIsChecking(value any) bool {
	detail, ok := value.(*consolev1.PullRequestDetail)
	return ok && detail.MergeState == "checking" && detail.GetSummary().GetState() == "open"
}

// Files lists one page of a PR's changed files without patches (paths, status,
// +/−). cursor is empty for the first page, else the previous page's cursor.
func (s *Service) Files(ctx context.Context, owner, repo string, number uint32, cursor string) (*consolev1.PullRequestFilesResponse, error) {
	page, err := parseFilesCursor(cursor)
	if err != nil {
		return nil, err
	}
	pageData, err := s.filesPage(ctx, owner, repo, number, page)
	if err != nil {
		return nil, err
	}
	out := &consolev1.PullRequestFilesResponse{HasMore: pageData.hasMore}
	if pageData.hasMore {
		out.Cursor = strconv.Itoa(page + 1)
	}
	for _, f := range pageData.files {
		additions, deletions := f.Additions, f.Deletions
		icon := fssvc.FileIconKey(f.Filename)
		out.Files = append(out.Files, &consolev1.PullRequestFile{
			Filename: f.Filename, Status: f.Status,
			Additions: &additions, Deletions: &deletions, IconKey: &icon,
		})
	}
	return out, nil
}

// FileDiff converts one changed file's GitHub patch into the unified-diff
// text the existing desktop and Android diff viewers render unchanged. It reads
// only the page that holds the file: the index recorded while listing says
// which, and a file never listed is searched for page by page.
func (s *Service) FileDiff(ctx context.Context, owner, repo string, number uint32, path string) (*consolev1.PullRequestFileDiffResponse, error) {
	prURL := fmt.Sprintf("https://github.com/%s/%s/pull/%d", owner, repo, number)
	find := func(page filesPage) *consolev1.PullRequestFileDiffResponse {
		for _, fd := range page.files {
			if fd.Filename != path {
				continue
			}
			if strings.TrimSpace(fd.Patch) == "" {
				// GitHub omits patches for very large or binary files.
				return &consolev1.PullRequestFileDiffResponse{Filename: path, TooLarge: true, Url: prURL}
			}
			text := unifiedDiff(fd.Filename, fd.Patch)
			return &consolev1.PullRequestFileDiffResponse{Filename: path, Url: prURL, ParsedDiff: diffsvc.DiffText(text)}
		}
		return nil
	}

	if known, ok := s.indexedPage(owner, repo, number, path); ok {
		page, err := s.filesPage(ctx, owner, repo, number, known)
		if err != nil {
			return nil, err
		}
		if found := find(page); found != nil {
			return found, nil
		}
	}
	for page := 1; page <= github.FilesMaxPages; page++ {
		data, err := s.filesPage(ctx, owner, repo, number, page)
		if err != nil {
			return nil, err
		}
		if found := find(data); found != nil {
			return found, nil
		}
		if !data.hasMore {
			break
		}
	}
	return nil, fmt.Errorf("File %q is not part of this pull request.", path)
}

// filesPage is one page of changed files, patches included, through the shared
// cache. Patches stay server-side: the list strips them, and a single file's
// patch leaves only when that file is opened.
type filesPage struct {
	files   []github.FileData
	hasMore bool
}

func (s *Service) filesPage(ctx context.Context, owner, repo string, number uint32, page int) (filesPage, error) {
	key := fmt.Sprintf("files|%s/%s|%d|%d", owner, repo, number, page)
	value, err := s.cachedAny(key, func() (any, error) {
		token, err := prToken()
		if err != nil {
			return nil, err
		}
		files, hasMore, err := github.FetchPRFilesPage(ctx, token, owner, repo, number, page)
		if err != nil {
			return nil, err
		}
		s.indexFiles(owner, repo, number, page, files)
		return filesPage{files: files, hasMore: hasMore}, nil
	})
	if err != nil {
		return filesPage{}, err
	}
	return value.(filesPage), nil
}

// parseFilesCursor turns a files cursor into a page number. The cursor is
// opaque to clients; it is the next page's number, and empty means the first.
func parseFilesCursor(cursor string) (int, error) {
	if cursor == "" {
		return 1, nil
	}
	page, err := strconv.Atoi(cursor)
	if err != nil || page < 1 || page > github.FilesMaxPages {
		return 0, errors.New("That page of changed files does not exist.")
	}
	return page, nil
}

// fileIndexTTL outlives a page's cache entry on purpose: a diff opened a minute
// after the list was read should still go straight to its page.
var fileIndexTTL = 10 * time.Minute

// fileIndexMax bounds how many PRs the index remembers.
var fileIndexMax = 64

type fileIndexEntry struct {
	pages map[string]int
	at    time.Time
}

func fileIndexKey(owner, repo string, number uint32) string {
	return fmt.Sprintf("%s/%s#%d", owner, repo, number)
}

// indexFiles records which page each file of a fetched page lives on.
func (s *Service) indexFiles(owner, repo string, number uint32, page int, files []github.FileData) {
	key := fileIndexKey(owner, repo, number)
	s.mu.Lock()
	defer s.mu.Unlock()
	entry, ok := s.fileIndex[key]
	if !ok || time.Since(entry.at) >= fileIndexTTL {
		if len(s.fileIndex) >= fileIndexMax {
			for k, e := range s.fileIndex {
				if time.Since(e.at) >= fileIndexTTL {
					delete(s.fileIndex, k)
				}
			}
			if len(s.fileIndex) >= fileIndexMax {
				s.fileIndex = map[string]*fileIndexEntry{}
			}
		}
		entry = &fileIndexEntry{pages: map[string]int{}}
		s.fileIndex[key] = entry
	}
	entry.at = time.Now()
	for _, f := range files {
		entry.pages[f.Filename] = page
	}
}

func (s *Service) indexedPage(owner, repo string, number uint32, path string) (int, bool) {
	s.mu.Lock()
	defer s.mu.Unlock()
	entry, ok := s.fileIndex[fileIndexKey(owner, repo, number)]
	if !ok || time.Since(entry.at) >= fileIndexTTL {
		return 0, false
	}
	page, ok := entry.pages[path]
	return page, ok
}

// cachedAny serves a 30s-cached response, coalescing concurrent identical
// reads into one upstream call (the providers/usage pattern).
func (s *Service) cachedAny(key string, fetch func() (any, error)) (any, error) {
	return s.cachedAnyTTL(key, prCacheTTL, fetch)
}

func (s *Service) cachedAnyTTL(key string, ttl time.Duration, fetch func() (any, error)) (any, error) {
	s.mu.Lock()
	if entry, ok := s.cache[key]; ok && time.Since(entry.fetchedAt) < entry.ttl {
		s.mu.Unlock()
		return entry.value, nil
	}
	if call, ok := s.inflight[key]; ok {
		s.mu.Unlock()
		<-call.done
		return call.value, call.err
	}
	call := &prCall{done: make(chan struct{})}
	s.inflight[key] = call
	s.mu.Unlock()

	call.value, call.err = fetch()
	close(call.done)

	s.mu.Lock()
	delete(s.inflight, key)
	// A "checking" detail is deliberately not cached: the next read should
	// get GitHub's verdict instead of the interim answer.
	if call.err == nil && !prIsChecking(call.value) {
		at := time.Now()
		s.cache[key] = prCacheEntry{value: call.value, fetchedAt: at, ttl: ttl}
		// One page of changed files can hold megabytes of patches, so an entry
		// leaves when it expires instead of waiting for a sweep.
		time.AfterFunc(ttl, func() {
			s.mu.Lock()
			if s.cache[key].fetchedAt.Equal(at) {
				delete(s.cache, key)
			}
			s.mu.Unlock()
		})
	}
	s.mu.Unlock()
	return call.value, call.err
}

// prToken loads the stored credential for this one call. The token never
// lands in a cache, a log line, or a response.
func prToken() (string, error) {
	cred, err := github.LoadCredential()
	if err != nil || strings.TrimSpace(cred.Token) == "" {
		return "", github.ErrNotConnected
	}
	return strings.TrimSpace(cred.Token), nil
}

// prListKey builds the cache key for a list read; repo is empty outside the
// repo scope.
func prListKey(scope, state, draft, head, base, author, projectID, repo, cursor string) string {
	return fmt.Sprintf("list|%s|%s|%s|%s|%s|%s|%s|%s|%s", scope, state, draft, head, base, author, projectID, repo, cursor)
}

// prListToProto maps rows to the trimmed wire type. Kept next to the list
// methods so the two stay in sync.
func prListToProto(rows []github.SummaryData) *consolev1.PullRequestListResponse {
	out := &consolev1.PullRequestListResponse{}
	for _, row := range rows {
		out.PullRequests = append(out.PullRequests, prSummaryToProto(row))
	}
	return out
}
