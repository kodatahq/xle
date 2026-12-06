// Site settings that are not benchmark numbers (those live in numbers.json).

// The public repo the plugin installs from (its marketplace points at the `plugin` branch).
const SOURCE_REPO = 'kodatahq/xle';

export const repoHref = `https://github.com/${SOURCE_REPO}`;

// The two lines typed in a Claude Code session: the same as the README's "Install from your agent".
export const installCommands = () => `/plugin marketplace add ${SOURCE_REPO}\n/plugin install xle@xle`;

// Codex steps, in the quickstart.
export const codexDocsHref = () => `${repoHref}/blob/main/docs/quickstart.md#install-it-from-your-agent`;

// "All install options": the getting-started guide in the repo.
export const installDocsHref = () => `${repoHref}/blob/main/docs/getting-started.md`;
