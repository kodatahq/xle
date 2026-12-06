// @ts-check
// Cloudflare Worker "xlsx-engine": serves the built site (static assets in dist/) and the
// early-access API. wrangler.jsonc sends /api/* here first (run_worker_first); every other
// request is answered from dist/ without running this code.
//
// GET  /api/early-access -> { open, fields, ... }: whether sign-ups are open and how to sign up.
// POST /api/early-access -> store a sign-up in D1 (binding DB). Logic: ../server/early-access.js.
// Setup: docs/early-access.md.
import { describe, handlePost, json } from '../server/early-access.js';

const ALLOW = { allow: 'GET, POST, OPTIONS' };

/**
 * @param {Request} request
 * @param {import('../server/early-access.js').Env & { ASSETS?: { fetch: typeof fetch } }} env
 * @param {import('../server/early-access.js').Deps} [deps] test hooks (fetch for Turnstile, clock)
 */
export async function handle(request, env, deps) {
  const { pathname } = new URL(request.url);
  if (pathname === '/api/early-access' || pathname === '/api/early-access/') {
    switch (request.method) {
      case 'GET':
      case 'HEAD':
        return describe(env);
      case 'POST':
        try {
          return await handlePost(request, env, deps);
        } catch (err) {
          console.error('early-access: unexpected error', err);
          return json(500, { ok: false, error: 'server_error', message: 'Something went wrong on our side. Try again in a minute.' });
        }
      case 'OPTIONS':
        return new Response(null, { status: 204, headers: ALLOW });
      default:
        return json(405, { ok: false, error: 'method_not_allowed', message: 'Use GET or POST.' }, ALLOW);
    }
  }
  if (pathname.startsWith('/api/')) return json(404, { ok: false, error: 'not_found', message: 'No such endpoint.' });
  if (env.ASSETS) return env.ASSETS.fetch(request);
  return new Response('Not found', { status: 404 });
}

export default {
  /** @param {Request} request @param {any} env */
  fetch: (request, env) => handle(request, env)
};
