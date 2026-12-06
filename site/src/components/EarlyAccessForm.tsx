import { useEffect, useId, useRef, useState, type FormEvent } from 'react';
import { EARLY_ACCESS_ENDPOINT, TURNSTILE_SITE_KEY } from '../config';

// Early-access sign-up form. Posts JSON to the Worker route /api/early-access (D1 + Turnstile).
// Until the owner finishes the Cloudflare setup (no Worker, no DB binding, no Turnstile secret or
// no site key), it shows "Sign-ups open soon" instead of a form that cannot work.

type TurnstileApi = {
  render: (el: HTMLElement, opts: Record<string, unknown>) => string;
  reset: (id?: string) => void;
  remove: (id?: string) => void;
};
declare global {
  interface Window {
    turnstile?: TurnstileApi;
  }
}

const STACKS = [
  { value: 'claude-code', label: 'Claude Code' },
  { value: 'codex', label: 'Codex' },
  { value: 'chatgpt', label: 'ChatGPT' },
  { value: 'custom', label: 'Custom agent' },
  { value: 'other', label: 'Other' }
] as const;

type Field = 'email' | 'name' | 'company' | 'role' | 'use_case' | 'agent_stack';
type Phase = 'checking' | 'closed' | 'open' | 'sending' | 'done';

const TURNSTILE_FLEXIBLE_MIN = 300;
// The widget's own box is display:none until Turnstile fills it (.ea-turnstile:empty), so measure
// the space its parent gives it.
function contentWidth(el: HTMLElement | null): number {
  if (!el) return 0;
  const cs = getComputedStyle(el);
  return el.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
}
const TURNSTILE_SRC = 'https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit';
let turnstileLoad: Promise<TurnstileApi> | null = null;

function loadTurnstile(): Promise<TurnstileApi> {
  if (window.turnstile) return Promise.resolve(window.turnstile);
  if (!turnstileLoad) {
    turnstileLoad = new Promise((resolve, reject) => {
      const s = document.createElement('script');
      s.src = TURNSTILE_SRC;
      s.async = true;
      s.defer = true;
      s.onload = () => (window.turnstile ? resolve(window.turnstile) : reject(new Error('turnstile missing')));
      s.onerror = () => {
        turnstileLoad = null;
        reject(new Error('turnstile failed to load'));
      };
      document.head.appendChild(s);
    });
  }
  return turnstileLoad;
}

/** Asks the endpoint whether sign-ups are open. Any failure (static preview, 404, timeout) means closed. */
async function signupsOpen(): Promise<boolean> {
  if (!TURNSTILE_SITE_KEY) return false;
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 5000);
  try {
    const res = await fetch(EARLY_ACCESS_ENDPOINT, { headers: { accept: 'application/json' }, signal: ctrl.signal });
    if (!res.ok || !(res.headers.get('content-type') || '').includes('application/json')) return false;
    const body = (await res.json()) as { open?: unknown };
    return body.open === true;
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
  }
}

export function EarlyAccessForm() {
  const uid = useId();
  const id = (f: string) => `${uid}-${f}`;
  const [phase, setPhase] = useState<Phase>('checking');
  const [errors, setErrors] = useState<Partial<Record<Field, string>>>({});
  const [formError, setFormError] = useState('');
  const [doneMessage, setDoneMessage] = useState('');
  const [token, setToken] = useState('');
  const [widgetFailed, setWidgetFailed] = useState(false);
  const widgetEl = useRef<HTMLDivElement>(null);
  const widgetId = useRef<string | undefined>(undefined);
  const statusRef = useRef<HTMLDivElement>(null);
  const emailRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let live = true;
    signupsOpen().then(open => live && setPhase(open ? 'open' : 'closed'));
    return () => {
      live = false;
    };
  }, []);

  const formShown = phase === 'open' || phase === 'sending';
  useEffect(() => {
    if (!formShown || widgetId.current || !widgetEl.current) return;
    let live = true;
    loadTurnstile()
      .then(ts => {
        if (!live || !widgetEl.current) return;
        const theme = document.documentElement.getAttribute('data-theme') === 'dark' ? 'dark' : 'light';
        widgetId.current = ts.render(widgetEl.current, {
          sitekey: TURNSTILE_SITE_KEY,
          theme,
          // 'flexible' needs at least 300px; on narrow phones (form under 300px wide) it would overflow
          // the card and the screen, so use the compact widget (150 x 140) there.
          size: contentWidth(widgetEl.current.parentElement) < TURNSTILE_FLEXIBLE_MIN ? 'compact' : 'flexible',
          action: 'early-access',
          callback: (t: string) => {
            setToken(t);
            setWidgetFailed(false);
          },
          'expired-callback': () => setToken(''),
          'error-callback': () => {
            setToken('');
            setWidgetFailed(true);
          }
        });
      })
      .catch(() => live && setWidgetFailed(true));
    return () => {
      // The form is leaving the page (sent, closed or unmounted): drop the widget with it.
      live = false;
      if (widgetId.current) window.turnstile?.remove(widgetId.current);
      widgetId.current = undefined;
    };
  }, [formShown]);

  const resetWidget = () => {
    setToken('');
    if (widgetId.current) window.turnstile?.reset(widgetId.current);
  };

  const onSubmit = async (e: FormEvent<HTMLFormElement>) => {
    e.preventDefault();
    if (phase === 'sending') return;
    const fd = new FormData(e.currentTarget);
    const get = (k: string) => String(fd.get(k) ?? '').trim();
    const payload = {
      email: get('email'),
      name: get('name'),
      company: get('company'),
      role: get('role'),
      use_case: get('use_case'),
      agent_stack: get('agent_stack'),
      website: get('website'),
      turnstile_token: token
    };

    setFormError('');
    if (!payload.email || !e.currentTarget.checkValidity()) {
      setErrors({ email: payload.email ? 'Enter a valid email address, like you@example.com.' : 'Enter your email address.' });
      emailRef.current?.focus();
      return;
    }
    if (!token) {
      setErrors({});
      setFormError(
        widgetFailed
          ? 'The verification check could not load. Turn off blockers for this page or try another browser.'
          : 'Wait for the verification check below to finish, then send again.'
      );
      statusRef.current?.focus();
      return;
    }

    setErrors({});
    setPhase('sending');
    try {
      const res = await fetch(EARLY_ACCESS_ENDPOINT, {
        method: 'POST',
        headers: { 'content-type': 'application/json', accept: 'application/json' },
        body: JSON.stringify(payload)
      });
      const body = (await res.json().catch(() => ({}))) as {
        ok?: boolean;
        error?: string;
        message?: string;
        fields?: Partial<Record<Field, string>>;
      };
      if (res.ok && body.ok) {
        setDoneMessage(body.message || "Thanks, you're on the list.");
        setPhase('done');
        return;
      }
      if (res.status === 503 || body.error === 'not_open') {
        setPhase('closed');
        return;
      }
      resetWidget();
      setPhase('open');
      if (body.fields && Object.keys(body.fields).length) {
        setErrors(body.fields);
        const first = Object.keys(body.fields)[0];
        document.getElementById(id(first))?.focus();
      } else {
        setFormError(body.message || 'Something went wrong. Try again in a minute.');
        statusRef.current?.focus();
      }
    } catch {
      resetWidget();
      setPhase('open');
      setFormError('Could not reach the server. Check your connection and try again.');
      statusRef.current?.focus();
    }
  };

  if (phase === 'checking') {
    return <div className="ea ea-pending" aria-busy="true" aria-label="Loading the early-access form" />;
  }

  if (phase === 'closed') {
    return (
      <div className="ea ea-note" role="status">
        <p className="ea-title">Sign-ups open soon.</p>
        <p className="ea-sub">The early-access list is not taking requests yet. Check back soon.</p>
      </div>
    );
  }

  if (phase === 'done') {
    return (
      <div className="ea ea-note ea-done" role="status" tabIndex={-1} ref={el => el?.focus()}>
        <p className="ea-title">
          <span className="ea-check" aria-hidden="true">✓</span> {doneMessage}
        </p>
        <p className="ea-sub">Nothing else to do for now.</p>
      </div>
    );
  }

  const describedBy = (f: Field, hint?: string) => [hint, errors[f] ? id(`${f}-err`) : ''].filter(Boolean).join(' ') || undefined;
  const err = (f: Field) =>
    errors[f] ? (
      <span className="ea-err" id={id(`${f}-err`)}>
        {errors[f]}
      </span>
    ) : null;
  const sending = phase === 'sending';

  return (
    <form className="ea" onSubmit={onSubmit} noValidate aria-labelledby={id('title')} aria-busy={sending}>
      <p className="ea-title" id={id('title')}>
        Request early access
      </p>
      <div className="ea-grid">
        <div className="ea-field ea-wide">
          <label htmlFor={id('email')}>
            Work email <span className="ea-req">(required)</span>
          </label>
          <input
            ref={emailRef}
            id={id('email')}
            name="email"
            type="email"
            autoComplete="email"
            inputMode="email"
            required
            maxLength={254}
            aria-invalid={errors.email ? true : undefined}
            aria-describedby={describedBy('email')}
          />
          {err('email')}
        </div>
        <div className="ea-field">
          <label htmlFor={id('name')}>Name</label>
          <input id={id('name')} name="name" autoComplete="name" maxLength={100} aria-invalid={errors.name ? true : undefined} aria-describedby={describedBy('name')} />
          {err('name')}
        </div>
        <div className="ea-field">
          <label htmlFor={id('company')}>Company</label>
          <input
            id={id('company')}
            name="company"
            autoComplete="organization"
            maxLength={100}
            aria-invalid={errors.company ? true : undefined}
            aria-describedby={describedBy('company')}
          />
          {err('company')}
        </div>
        <div className="ea-field">
          <label htmlFor={id('role')}>Role</label>
          <input
            id={id('role')}
            name="role"
            autoComplete="organization-title"
            maxLength={100}
            aria-invalid={errors.role ? true : undefined}
            aria-describedby={describedBy('role')}
          />
          {err('role')}
        </div>
        <div className="ea-field">
          <label htmlFor={id('agent_stack')}>Agent you use</label>
          <select id={id('agent_stack')} name="agent_stack" defaultValue="" aria-invalid={errors.agent_stack ? true : undefined} aria-describedby={describedBy('agent_stack')}>
            <option value="">Choose one</option>
            {STACKS.map(s => (
              <option key={s.value} value={s.value}>
                {s.label}
              </option>
            ))}
          </select>
          {err('agent_stack')}
        </div>
        <div className="ea-field ea-wide">
          <label htmlFor={id('use_case')}>What would you use xle for?</label>
          <input
            id={id('use_case')}
            name="use_case"
            maxLength={500}
            placeholder="e.g. monthly reporting workbooks, financial models"
            aria-invalid={errors.use_case ? true : undefined}
            aria-describedby={describedBy('use_case')}
          />
          {err('use_case')}
        </div>
        {/* Honeypot: hidden from people and assistive tech; bots that fill it are dropped server-side. */}
        <div className="ea-hp" aria-hidden="true">
          <label htmlFor={id('website')}>Website</label>
          <input id={id('website')} name="website" tabIndex={-1} autoComplete="off" />
        </div>
      </div>

      <div className="ea-turnstile" ref={widgetEl} />

      <div className="ea-status" ref={statusRef} tabIndex={-1} role="alert">
        {formError}
      </div>

      <div className="ea-actions">
        <button type="submit" className="btn" disabled={sending}>
          {sending ? 'Sending…' : 'Request early access'}
        </button>
        <p className="ea-privacy">
          We store what you enter here, plus a one-way hash of your IP to stop spam, and use it only to contact you about xle.
        </p>
      </div>
    </form>
  );
}
