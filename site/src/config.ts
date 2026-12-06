// Site settings that are not benchmark numbers (those live in numbers.json).

// Early-access form (src/components/EarlyAccessForm.tsx) -> Worker route (worker/index.js -> server/early-access.js).
export const EARLY_ACCESS_ENDPOINT = '/api/early-access';

// Turnstile site key for xle.mrpt.dev (widget created by the owner; see docs/early-access.md).
// It is public by design (it ships in the page). If emptied, the form shows "Sign-ups open soon".
const SITE_KEY = '0x4AAAAAAGd_nnC2YFGma7VL';

// A VITE_TURNSTILE_SITE_KEY build variable wins over SITE_KEY: `npm run dev:worker` uses it for
// Cloudflare's always-pass test key (.env.localdev).
export const TURNSTILE_SITE_KEY: string = import.meta.env.VITE_TURNSTILE_SITE_KEY || SITE_KEY;

// The repo the plugin installs from (public; its marketplace points at the `plugin` branch).
const SOURCE_REPO = 'kodatahq/xle';

export const installCommands = () => `claude plugin marketplace add ${SOURCE_REPO}\nclaude plugin install xle@xle`;

// "All install options": the getting-started guide in the repo.
export const installDocsHref = () => `https://github.com/${SOURCE_REPO}/blob/main/docs/getting-started.md`;
