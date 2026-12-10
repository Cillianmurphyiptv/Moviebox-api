# Separate MovieBox Render API

**Status: code builds and automated tests pass. Live upstream access is NOT confirmed. A real search from this workspace returned HTTP 502 (MovieBox search unavailable). Do not switch your working Castle setup to this service.** This is a testable implementation, not a claim of working playback.

## Included
- New Rust HTTP backend extracted from MovieBox-Tui commit `b93f4fc25f1beff202f46aa26c5f7900a4cac756`, not the terminal UI or archived Python add-on.
- `moviebox.ts`: imported Supabase provider module only. No `index.ts`, no Castle changes, no Supabase database writes.
- Dockerfile, Cargo.lock, Render blueprint, upstream licenses and file provenance.
- Original signing/session/stream parsing logic, including signed DASH cookies and deprecation-clip handling. Forged X-Forwarded-For removed.
- Only JSON and links traverse this API. No media proxy, manifest rewriting, download endpoint, or background keepalive.

## Test deployment (new Render project)
1. Put this folder's contents at the root of a NEW GitHub repository.
2. Create a Render Blueprint using that repository and `render.yaml`. Alternatively create a Docker Web Service, Free plan, health path `/health`, and set a randomly generated `MOVIEBOX_API_KEY` of at least 32 characters.
3. Copy the generated MovieBox key from Render into your Supabase Edge Function secrets as `MOVIEBOX_API_KEY`. Set `MOVIEBOX_API_URL` to the service origin, e.g. `https://your-service.onrender.com` (no path).
4. Test upstream search on Render BEFORE integration. The public `/health` only proves that the API process is running, not MovieBox connectivity:

```sh
curl https://YOUR-SERVICE.onrender.com/health
curl https://YOUR-SERVICE.onrender.com/v1/search \
  -H "Authorization: Bearer $MOVIEBOX_API_KEY" \
  -H 'Content-Type: application/json' \
  --data '{"query":"Big Buck Bunny","type":"movie"}'
```

401 means your API key does not match. 502 means upstream failure; 504 means upstream timeout. A successful search may legitimately have no matching results. Service hosting and upstream availability must be checked independently.

Render free cold starts can exceed the app deadline. Two free services share workspace hours; this does not make Castle and MovieBox both always-on free all month. No keepalive is included.

## Import into your existing Supabase function

Copy `moviebox.ts` alongside your existing index.ts. Your existing code already loads the TMDB key from Table Editor. **Keep that table-reading code; pass its resulting string here. No new TMDB secret is required.** The actual table schema was not supplied, so this package does not guess or change your database.

```ts
import { getMovieboxStreams } from "./moviebox.ts";

// Inside your existing handler, after it loads your existing TMDB key:
let movieboxStreams = [];
try {
  movieboxStreams = await getMovieboxStreams(
    { type, id, season, episode },
    { tmdbKey: yourExistingLoadedTmdbKey },
  );
} catch {
  // Keep your current Castle result/fallback; never return keys or tokens.
}
// Merge movieboxStreams with the Castle streams using your existing response code.
```

`yourExistingLoadedTmdbKey` is an illustrative variable name, not a database column. Exact integration into your current handler has not been performed because that file was not supplied. Do not blindly replace its existing code or redeploy it before the isolated service test succeeds.

Module exports `getMovieboxStreams` (array) and `moviebox` (envelope). It fetches TMDB metadata using the supplied key, searches this backend, requires one exact normalized title/year match, then requests that subject's streams. Ambiguous/missing-year results fail closed. This intentionally misses some valid dubbed/localized listings rather than returning a wrong film. No fuzzy guessing or arbitrary provider IDs from the Android app.

Result: `{success,count,streams:[{label,url,quality,provider,headers}]}`. Movies use zero/omitted season/episode internally; series require positive season and episode. Preserve each returned URL exactly, including signed query strings, and apply playback headers (especially Cookie). Media3 must support the returned container/manifest. IP-bound cookies/links, DRM, geographic restrictions, server-IP restrictions, and real Android playback are not resolved or verified by these unit tests.

## HTTP endpoints
- `GET /health`: public liveness only.
- `POST /v1/search`: protected, JSON `{query,type}`; returns catalog results.
- `POST /v1/streams`: protected, JSON `{subject_id,type,season?,episode?}`; returns app envelope.

Protected routes require `Authorization: Bearer <MOVIEBOX_API_KEY>`. Keep this key server-side, not in Android. Four concurrent provider requests maximum; excess gets 429. Requests time out instead of running indefinitely. No signed-stream cache. Requests to non-HTTPS/unresolved embed stream URLs are filtered from output. Upstream API calls use the upstream's own protocol and third-party client identity constants; this is not an officially authorized MovieBox API or a guarantee of availability. Use only content you have permission to access.

## Tests and limitations

```sh
cargo test --locked
npx --yes deno check moviebox.ts
npx --yes deno test --allow-env moviebox_test.ts
```

Observed in this workspace: 54 Rust unit tests passed (including upstream parser/signature/session tests and wrapper health/auth/input tests); TypeScript results are recorded in `TEST-RESULTS.md`. Live authenticated search returned 502. No successful stream discovery, CDN playback, Render deployment, Docker build, Supabase deployment, or Android test has been established. Rust compilation was tested locally, not inside Docker. No secrets or user accounts were accessed.

The extraction script and original ZIP are intentionally excluded from the compact deploy package. `PROVENANCE.json` records original/adapted hashes. Upstream licenses are retained. This project compiles only the provider and HTTP server, not upstream's terminal/player UI.
