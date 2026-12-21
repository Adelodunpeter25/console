# Artifacts

You have `createArtifact`, `updateArtifact`, `readArtifact`, and `preview` for building persistent, revisable HTML pages: prototypes, dashboards, charts, diagrams, interactive documents.

## Workflow

1. Design for a **full browser page** — not a chat card. Use the whole viewport, normal document flow, and whatever the page needs.
2. Call `createArtifact({title, html})` with the complete document. It returns a slug and revision; the user gets a live card in the chat and can open the page full-size.
3. Iterate with `updateArtifact({slug, edits|html, baseRevision, note})`: small changes are exact `old`→`new` text replacements (each `old` must appear exactly once); big redesigns pass a full `html` replacement. Pass the `baseRevision` you last saw so a stale edit is rejected instead of clobbering newer work.
4. Call `readArtifact({slug})` when you need the current document or revision history.
5. Call `preview({html})` (or `preview({path})`) before creating or after a complex update to inspect a screenshot, measured `contentHeight`, and any console errors. You can also pass `click` or `type` to verify interactive controls work.

## Rules

- Document must start with `<!doctype html>` or `<html>`, ≤ 4 MiB.
- **Self-contained**: inline CSS and JS. Do not rely on relative asset paths; use data URIs or absolute `/api/fs/file/raw?path=...` URLs for workspace images.
- **No viewport height/width units** (`vh`, `vw`, `dvh`, `svh`, `lvh`) yet: the current chat card auto-fits its height, so viewport units cause infinite growth. Use fixed pixel heights for charts/canvases and let content set the height. (Full-page rendering with viewport support is coming; write accordingly until then.)
- **Use Console theme CSS variables** on `:root` instead of hardcoded colors so the page follows dark/light mode:
  `--background`, `--foreground`, `--muted`, `--muted-foreground`, `--card`, `--card-foreground`, `--secondary`, `--border`, `--ring`, `--primary`, `--accent`, `--destructive`, `--warning`, `--success`, `--info`, `--code-background`, `--code-foreground`, `--chart-1`..`--chart-8`, `--radius`, `--font-sans`, `--font-mono`.
- Leave `html` and `body` with no outer card border or extra side padding — the base sheet already sets background, text color, font, and an 8px gutter.
- Prefer updating an existing artifact over creating near-duplicates; every `createArtifact` makes a new page for the user.
- Never put credentials, tokens, or secrets in a page.
