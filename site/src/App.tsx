import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import BlurText from './components/reactbits/BlurText/BlurText';
import CountUp from './components/reactbits/CountUp/CountUp';
import N from './numbers.json';
import { codexDocsHref, installCommands, installDocsHref, repoHref } from './config';

type Theme = 'light' | 'dark';
const INSTALL = installCommands();

function useTheme(): [Theme, () => void] {
  const [theme, setTheme] = useState<Theme>(
    () => (document.documentElement.getAttribute('data-theme') as Theme) || 'light'
  );
  useEffect(() => {
    document.documentElement.setAttribute('data-theme', theme);
  }, [theme]);
  const toggle = useCallback(() => {
    setTheme(t => {
      const next = t === 'dark' ? 'light' : 'dark';
      try {
        localStorage.setItem('xle-theme', next);
      } catch {
        /* storage blocked: the toggle still works for this visit */
      }
      return next;
    });
  }, []);
  return [theme, toggle];
}

function useInView<T extends Element>(): [React.RefObject<T | null>, boolean] {
  const ref = useRef<T>(null);
  const [seen, setSeen] = useState(false);
  useEffect(() => {
    const el = ref.current;
    if (!el || seen) return;
    if (typeof IntersectionObserver === 'undefined') {
      setSeen(true);
      return;
    }
    const io = new IntersectionObserver(
      entries => {
        if (entries.some(e => e.isIntersecting)) {
          setSeen(true);
          io.disconnect();
        }
      },
      { threshold: 0.3 }
    );
    io.observe(el);
    return () => io.disconnect();
  }, [seen]);
  return [ref, seen];
}

const CopyIcon = () => (
  <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
    <rect x="9" y="9" width="12" height="12" rx="2" />
    <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1" />
  </svg>
);

const CheckIcon = () => (
  <svg viewBox="0 0 24 24" width="16" height="16" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="2.5" strokeLinecap="round" strokeLinejoin="round">
    <path d="M20 6 9 17l-5-5" />
  </svg>
);

// Icon-only copy control, pinned to the top-right corner of a code box (see .copy in styles.css).
function CopyButton({ text }: { text: string }) {
  const [done, setDone] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setDone(true);
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setDone(false), 1500);
    } catch {
      /* clipboard unavailable: the text stays selectable */
    }
  };
  const label = done ? 'Copied' : 'Copy';
  return (
    <button type="button" className={`copy${done ? ' done' : ''}`} onClick={copy} aria-label={label} data-tip={label}>
      {done ? <CheckIcon /> : <CopyIcon />}
      <span className="sr-only" aria-live="polite">
        {done ? 'Copied to clipboard' : ''}
      </span>
    </button>
  );
}

const GitHubMark = () => (
  <svg viewBox="0 0 16 16" width="18" height="18" aria-hidden="true">
    <path
      fill="currentColor"
      d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82.64-.18 1.32-.27 2-.27.68 0 1.36.09 2 .27 1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.013 8.013 0 0 0 16 8c0-4.42-3.58-8-8-8z"
    />
  </svg>
);

function Install({ id }: { id: string }) {
  return (
    <div className="install" aria-labelledby={id}>
      <div className="install-head">
        <p className="install-tag" id={id}>
          <span className="dot" aria-hidden="true" />
          Install from your agent
        </p>
        <p className="install-note">Claude Code: type these two lines in a session.</p>
      </div>
      <div className="code">
        <pre tabIndex={0} aria-label="Install the xle plugin in Claude Code">
          <code>
            {INSTALL.split('\n').map(line => (
              <span key={line} className="code-line">
                <span className="prompt" aria-hidden="true">&gt; </span>
                {line}
              </span>
            ))}
          </code>
        </pre>
        <CopyButton text={INSTALL} />
      </div>
      <div className="install-actions">
        <a className="btn" href={repoHref}>
          <GitHubMark />
          View on GitHub
        </a>
        <span className="install-alt">
          Using Codex? <a href={codexDocsHref()}>Install steps for Codex</a>.
        </span>
      </div>
    </div>
  );
}

function Num({ value, suffix = '%' }: { value: number; suffix?: string }) {
  return (
    <>
      <span aria-hidden="true">
        <CountUp to={value} suffix={suffix} duration={1.2} />
      </span>
      <span className="sr-only">
        {value}
        {suffix}
      </span>
    </>
  );
}

type Duel = { kicker: string; title: string; them: { label: string; value: number }; us: { label: string; value: number } };

function DuelCard({ d }: { d: Duel }) {
  const [ref, seen] = useInView<HTMLDivElement>();
  return (
    <div className={`duel ${seen ? 'in' : ''}`} ref={ref}>
      <p className="kicker">{d.kicker}</p>
      <h3>{d.title}</h3>
      <dl className="duel-bars">
        <div className="bar-row ours">
          <dt>{d.us.label}</dt>
          <dd>
            <span className="track">
              <span className="fill" style={{ width: seen ? `${d.us.value}%` : 0 }} />
            </span>
            <span className="val">{seen ? <Num value={d.us.value} /> : <span className="sr-only">{d.us.value}%</span>}</span>
          </dd>
        </div>
        <div className="bar-row">
          <dt>{d.them.label}</dt>
          <dd>
            <span className="track">
              <span className="fill" style={{ width: seen ? `${d.them.value}%` : 0 }} />
            </span>
            <span className="val">{d.them.value}%</span>
          </dd>
        </div>
      </dl>
    </div>
  );
}

// Bar cards (library chart). Bars are out of `total`.
type H2HRow = { label: string; value: number; shown: string; ours?: boolean };
type H2H = { kicker: string; title: string; rows: H2HRow[] };

function H2HCard({ d, total }: { d: H2H; total: number }) {
  const [ref, seen] = useInView<HTMLDivElement>();
  return (
    <div className={`duel h2h ${seen ? 'in' : ''}`} ref={ref}>
      <p className="kicker">{d.kicker}</p>
      <h3>{d.title}</h3>
      <dl className="duel-bars">
        {d.rows.map(r => (
          <div key={r.label} className={`bar-row${r.ours ? ' ours' : ''}`}>
            <dt>
              <span>{r.label}</span>
              <span className="val">
                {r.shown}
                <span className="of"> /{total}</span>
              </span>
            </dt>
            <dd>
              <span className="track">
                <span className="fill" style={{ width: seen ? `${(r.value / total) * 100}%` : 0 }} />
              </span>
            </dd>
          </div>
        ))}
      </dl>
    </div>
  );
}

const Yes = ({ note }: { note?: string }) => (
  <span className="mark yes">
    <svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
      <path d="M4.5 10.5l3.5 3.5 7.5-8" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
    <span className="sr-only">Yes</span>
    {note ? <span className="mark-note">{note}</span> : null}
  </span>
);
const No = ({ note }: { note?: string }) => (
  <span className="mark no">
    <svg viewBox="0 0 20 20" width="20" height="20" aria-hidden="true">
      <path d="M6 6l8 8M14 6l-8 8" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" />
    </svg>
    <span className="sr-only">No</span>
    {note ? <span className="mark-note">{note}</span> : null}
  </span>
);

// The agent benchmark is SpreadsheetBench (RUCKBReasoning): links to its own site, paper and dataset.
const SpreadsheetBench = {
  site: 'https://spreadsheetbench.github.io/',
  paper: 'https://arxiv.org/abs/2406.14991',
  dataset: 'https://huggingface.co/datasets/KAKA22/SpreadsheetBench'
};
const SsbNote = () => (
  <>
    Tasks from <a href={SpreadsheetBench.site}>SpreadsheetBench</a> Verified, a public benchmark of real spreadsheet tasks (
    <a href={SpreadsheetBench.paper}>paper</a>, <a href={SpreadsheetBench.dataset}>dataset</a>); we used it to measure and
    improve xle.
  </>
);

// Thresholds for the checkmarks; stated under the table and in "How we measured".
const ACCURATE = 80;
const SAFE = 95;
const IN_PLACE: Record<string, boolean> = { B: true, A: false, C: false, D: true, E: false };
const SHORT: Record<string, { name: string; kind: string }> = {
  B: { name: 'xle', kind: 'plugin, MCP, CLI' },
  A: { name: 'Python + openpyxl', kind: "Claude's usual way" },
  C: { name: 'excel-mcp-server', kind: 'haris-musa, 46 tools' },
  D: { name: 'excel-mcp-server', kind: 'negokaz, 6 tools' },
  E: { name: 'exceljs', kind: 'Node library' }
};

function Compare() {
  return (
    <div className="table-scroll" tabIndex={0} role="region" aria-label="Comparison table">
      <table className="compare">
        <thead>
          <tr>
            <th scope="col">Tool</th>
            <th scope="col">Right and undamaged</th>
            <th scope="col">Accurate</th>
            <th scope="col">Safe</th>
            <th scope="col">Edits in place</th>
            <th scope="col">Open source</th>
          </tr>
        </thead>
        <tbody>
          {N.tools.rows.map(r => {
            const s = SHORT[r.id];
            const ours = 'ours' in r && r.ours;
            return (
              <tr key={r.id} className={ours ? 'ours' : ''}>
                <th scope="row">
                  {s.name}
                  <span className="cell-sub">{s.kind}</span>
                </th>
                <td className="num">{r.rightUndamaged}%</td>
                <td>{r.correct >= ACCURATE ? <Yes note={`${r.correct}%`} /> : <No note={`${r.correct}%`} />}</td>
                <td>{r.undamaged >= SAFE ? <Yes note={`${r.undamaged}%`} /> : <No note={`${r.undamaged}%`} />}</td>
                <td>{IN_PLACE[r.id] ? <Yes /> : <No />}</td>
                <td>{ours ? <Yes note="AGPL" /> : <Yes note="MIT" />}</td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

type Verb = { title: string; ask: string; result: ReactNode };
const VERBS: Verb[] = [
  {
    title: 'Read and summarise a workbook',
    ask: 'What is in board-pack.xlsx?',
    result: '4 sheets, 2 tables, 3 charts. Revenue is in Sales!B2:B14, totals are formulas.'
  },
  {
    title: 'Update values and formulas',
    ask: 'Set March rent to 2,400 and make C10 the sum of C2:C9.',
    result: 'Two cells changed. Styles, colours and number formats stay as they were.'
  },
  {
    title: 'Add rows, columns and sheets',
    ask: 'Add a row for Berlin under Paris, and a sheet for 2027.',
    result: 'Every formula, named range and chart range moves with the new row.'
  },
  {
    title: 'Calculate and what-if',
    ask: 'What price gets the margin to 30%?',
    result: 'Goal seek on the real model: the price that hits 30%, and the formulas it went through.'
  },
  {
    title: 'Create workbooks and charts',
    ask: 'Make a sheet of monthly sales with a line chart.',
    result: 'A new .xlsx with a styled table and a native Excel chart, not a picture.'
  },
  {
    title: 'Open old .xls and CSV',
    ask: 'Open last year’s .xls export and make it a proper workbook.',
    result: 'CSV, .xls, .xlsb and .ods come in as a clean .xlsx.'
  },
  {
    title: 'Check a model for errors',
    ask: 'Is anything wrong in this forecast?',
    result: 'A #REF! in F12, a typed-in total in D20 and a SUM that stops at row 40.'
  }
];

function Verbs() {
  return (
    <ul className="verbs">
      {VERBS.map(v => (
        <li key={v.title}>
          <h3>{v.title}</h3>
          <p className="verb-ask">
            <span className="who">You</span>
            {v.ask}
          </p>
          <p className="verb-result">
            <span className="who">Agent + xle</span>
            {v.result}
          </p>
        </li>
      ))}
    </ul>
  );
}

// The worked example under the hero. Illustrative workbook, not a benchmark result.
const MONTHS = ['Jul', 'Aug', 'Sep'];
const LINES: { name: string; v: number[] }[] = [
  { name: 'Salaries', v: [120, 124, 126] },
  { name: 'Rent', v: [18, 18, 18] },
  { name: 'Software', v: [9, 11, 11] },
  { name: 'Marketing', v: [22, 30, 26] }
];
const TOTALS = MONTHS.map((_, i) => LINES.reduce((a, l) => a + l.v[i], 0));
const COLS = ['B', 'C', 'D'];

function DemoChart() {
  // Stacked columns, one per month. Drawn to scale from LINES.
  const max = 200;
  const H = 120;
  const barW = 34;
  const gap = 30;
  const x0 = 30;
  const series = ['var(--s1)', 'var(--s2)', 'var(--s3)', 'var(--s4)'];
  return (
    <svg viewBox="0 0 230 160" className="demo-chart-svg" role="img" aria-label="Stacked column chart of the Q3 forecast by month">
      {[0, 100, 200].map(t => (
        <g key={t}>
          <line x1={x0 - 4} x2={220} y1={10 + H - (t / max) * H} y2={10 + H - (t / max) * H} stroke="var(--grid-line)" />
          <text x={x0 - 8} y={14 + H - (t / max) * H} textAnchor="end" className="axis">
            {t}
          </text>
        </g>
      ))}
      {MONTHS.map((m, i) => {
        let y = 10 + H;
        const x = x0 + 12 + i * (barW + gap);
        return (
          <g key={m}>
            {LINES.map((l, j) => {
              const h = (l.v[i] / max) * H;
              y -= h;
              return <rect key={l.name} x={x} y={y} width={barW} height={h} fill={series[j]} />;
            })}
            <text x={x + barW / 2} y={10 + H + 16} textAnchor="middle" className="axis">
              {m}
            </text>
          </g>
        );
      })}
    </svg>
  );
}

function Demo() {
  return (
    <figure className="demo" aria-labelledby="demo-caption">
      <div className="demo-chat">
        <p className="chat-label">Your agent</p>
        <div className="bubble user">
          Update the Q3 forecast in <code>budget.xlsx</code> with these numbers and add a total row.
          <span className="attach">q3-numbers.txt</span>
        </div>
        <p className="tool-call">
          <span className="sr-only">Tools the agent called: </span>
          <span>xle summary</span>
          <span>xle set</span>
          <span>xle diff</span>
        </p>
        <div className="bubble agent">
          Done. I updated 12 cells in <strong>Forecast!B2:D5</strong> and added a <strong>Total</strong> row with{' '}
          <code>=SUM</code> formulas. xle checked the file: nothing else changed.
        </div>
      </div>

      <div className="demo-sheet">
        <div className="xl-titlebar">
          <span className="xl-dots" aria-hidden="true">
            <i />
            <i />
            <i />
          </span>
          budget.xlsx
        </div>
        <div className="xl-fx">
          <span className="xl-ref">B6</span>
          <span className="xl-fx-sign">fx</span>
          <code>=SUM(B2:B5)</code>
        </div>
        <div className="xl-body">
          <div className="xl-grid-wrap">
            <table className="xl-grid">
              <caption className="sr-only">Forecast sheet after the edit. Changed cells are highlighted.</caption>
              <thead>
                <tr>
                  <th aria-hidden="true" />
                  <th scope="col">A</th>
                  {COLS.map(c => (
                    <th scope="col" key={c}>
                      {c}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                <tr>
                  <th scope="row">1</th>
                  <td className="hdr">Q3 ($k)</td>
                  {MONTHS.map(m => (
                    <td key={m} className="hdr num">
                      {m}
                    </td>
                  ))}
                </tr>
                {LINES.map((l, r) => (
                  <tr key={l.name}>
                    <th scope="row">{r + 2}</th>
                    <td>{l.name}</td>
                    {l.v.map((v, i) => (
                      <td key={i} className="num changed">
                        {v}
                        <span className="sr-only"> (changed)</span>
                      </td>
                    ))}
                  </tr>
                ))}
                <tr className="added">
                  <th scope="row">6</th>
                  <td className="total">Total</td>
                  {TOTALS.map((t, i) => (
                    <td key={i} className={`num total${i === 0 ? ' active' : ''}`}>
                      {t}
                      <span className="sr-only"> (new formula =SUM({COLS[i]}2:{COLS[i]}5))</span>
                    </td>
                  ))}
                </tr>
              </tbody>
            </table>
          </div>
          <div className="xl-chart">
            <p className="xl-chart-title">Q3 spend</p>
            <DemoChart />
            <span className="badge">Chart untouched</span>
          </div>
        </div>
        <div className="xl-tabs" aria-label="Sheets">
          <span className="tab on">Forecast</span>
          <span className="tab">
            Pivot <span className="badge small">untouched</span>
          </span>
          <span className="tab">Data</span>
        </div>
      </div>

      <figcaption className="demo-did" id="demo-caption">
        <strong>What xle did:</strong> changed 12 cells, added one formula row, and left the chart and the pivot table
        byte-for-byte untouched.
        <span className="muted"> Example workbook.</span>
      </figcaption>
    </figure>
  );
}

export default function App() {
  const [theme, toggleTheme] = useTheme();
  const dark = theme === 'dark';
  const h = N.hidden;
  const p = N.practice;

  const lib: H2H = {
    kicker: 'Libraries · one cell edited',
    title: `${N.library.intact.find(r => 'ours' in r && r.ours)?.n} of ${N.library.files} files left fully intact.`,
    rows: N.library.intact.map(r => ({ label: r.label, value: r.n, shown: `${r.n}`, ours: 'ours' in r && r.ours }))
  };

  const duels: Duel[] = [
    {
      kicker: 'Hidden test tasks · Claude Sonnet',
      title: 'Same model. More right, less damage.',
      us: { label: 'With xle', value: h.rightUndamaged.xle },
      them: { label: 'Usual tools (Python + openpyxl)', value: h.rightUndamaged.usual }
    },
    {
      kicker: 'Practice tasks · formulas required',
      title: 'A small model with xle beats a bigger one without.',
      us: { label: 'Haiku + xle', value: p.haikuXle },
      them: { label: 'Sonnet, usual tools', value: p.sonnetUsual }
    }
  ];

  return (
    <>
      <a className="skip" href="#main">
        Skip to content
      </a>
      <header className="nav">
        <div className="wrap nav-inner">
          <a href="#top" className="logo" aria-label="xle home">
            <svg viewBox="0 0 32 32" width="24" height="24" aria-hidden="true">
              <rect width="32" height="32" rx="7" fill="var(--accent)" />
              <path d="M9 9l14 14M23 9L9 23" stroke="var(--on-accent)" strokeWidth="3.2" strokeLinecap="round" />
            </svg>
            xle
          </a>
          <nav aria-label="Sections">
            <a href="#can-do">What it does</a>
            <a href="#proof">Results</a>
            <a href="#compare">Compare</a>
            <a href="#install">Install</a>
            <a href={repoHref}>GitHub</a>
          </nav>
          <button
            type="button"
            className="theme-toggle"
            onClick={toggleTheme}
            aria-label={dark ? 'Switch to light theme' : 'Switch to dark theme'}
          >
            {dark ? (
              <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><circle cx="12" cy="12" r="4.5" fill="currentColor" /><g stroke="currentColor" strokeWidth="2" strokeLinecap="round"><path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" /></g></svg>
            ) : (
              <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true"><path d="M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z" fill="currentColor" /></svg>
            )}
          </button>
        </div>
      </header>

      <main id="main">
        {/* 1. Hero */}
        <section className="hero" id="top">
          <div className="wrap">
            <h1 className="sr-only">Give your agent Excel superpowers.</h1>
            <div className="h1" aria-hidden="true">
              <BlurText text="Give your agent" delay={70} animateBy="words" direction="bottom" className="h1-line" />
              <BlurText text="Excel superpowers." delay={70} animateBy="words" direction="bottom" className="h1-line h1-accent" />
            </div>
            <p className="hero-claim">
              <span className="hero-claim-num">{h.rightUndamaged.xle}%</span>
              <span className="hero-claim-text">
                of <a href={SpreadsheetBench.site}>SpreadsheetBench</a> tasks done right, file left intact, with xle.{' '}
                <span className="hero-claim-them">{h.rightUndamaged.usual}% with Python + openpyxl.</span>
              </span>
              <span className="hero-claim-how">
                Same agent and model (Claude Sonnet), 300 held-out tasks, 3 repeats. <a href="#proof">Results</a> ·{' '}
                <a href="#method">How we measured</a>
              </span>
            </p>
            <p className="lead">
              xle is a library your AI agent (Claude, Codex, any MCP agent) uses to open, read, edit, calculate and create
              Excel files, without breaking charts, formulas or macros.
            </p>
            <div className="hero-install">
              <Install id="install-hero" />
            </div>
          </div>
        </section>

        {/* 2. Example */}
        <section className="example" id="example" aria-labelledby="example-title">
          <div className="wrap">
            <h2 id="example-title" className="sr-only">
              An example
            </h2>
            <Demo />
          </div>
        </section>

        {/* 3. What your agent can do */}
        <section className="section" id="can-do" aria-labelledby="can-do-title">
          <div className="wrap">
            <h2 id="can-do-title">What your agent can do with xle.</h2>
            <p className="section-lead">Ask in plain words. Your agent picks the right xle tool and shows you what changed.</p>
            <Verbs />
          </div>
        </section>

        {/* 4. Proof */}
        <section className="section" id="proof" aria-labelledby="proof-title">
          <div className="wrap">
            <h2 id="proof-title">Same model. Better results with xle.</h2>
            <p className="section-lead">
              We gave the same agent the same Excel tasks, with and without xle. Right and undamaged: the answer is correct and
              nothing else in the file changed.
            </p>
            <div className="duels">
              {duels.map(d => (
                <DuelCard key={d.title} d={d} />
              ))}
            </div>
            <p className="fine">
              {h.runs.toLocaleString('en')} agent runs, same prompt in both arms. <SsbNote /> <a href="#method">How we measured</a>
            </p>
          </div>
        </section>

        {/* 6. Compare */}
        <section className="section" id="compare" aria-labelledby="compare-title">
          <div className="wrap">
            <h2 id="compare-title">The best of the open-source Excel tools we tested.</h2>
            <p className="section-lead">
              Claude Sonnet, 300 hidden test tasks, each tool sandboxed the same way. Only xle is both accurate and safe.
            </p>
            <Compare />
            <p className="fine">
              <SsbNote /> Accurate: at least {ACCURATE}% correct answers. Safe: at least {SAFE}% of files undamaged. <a href="#method">How we measured</a>
            </p>
            <div className="lib-chart">
              <H2HCard d={lib} total={N.library.files} />
              <p className="fine">
                {N.library.files} real-world workbooks, one cell changed and saved by each library. Intact: no lost charts, pivots,
                macros or images, no changed values, formulas or styles. Run of {N.library.date}. <a href="#method">How we measured</a>
              </p>
            </div>
          </div>
        </section>

        {/* 7. Install */}
        <section className="section cta" id="install" aria-labelledby="cta-title">
          <div className="wrap narrow center">
            <h2 id="cta-title">Give your agent xle.</h2>
            <p className="section-lead">Two commands in Claude Code. Then just ask your agent to open a spreadsheet.</p>
            <div className="cta-install">
              <Install id="install-cta" />
            </div>
            <p className="fine">
              Claude Desktop, Cursor, any MCP client, the CLI, Python and Node:{' '}
              <a href={installDocsHref()}>all install options</a>.
            </p>
            <p className="licence">
              Open source under AGPL-3.0. Commercial licence for closed-source products, hosted services
              and agent platforms.
            </p>
          </div>
        </section>

        {/* How we measured */}
        <section className="method" id="method" aria-labelledby="method-title">
          <div className="wrap">
            <h2 id="method-title">How we measured</h2>
            <div className="method-grid">
              <div>
                <h3>Setup</h3>
                <ul>
                  <li>
                    <strong>Hidden test tasks</strong>: {h.detail} {h.runs.toLocaleString('en')} agent runs in total, with Tickmark.
                  </li>
                  <li>
                    <strong>Practice tasks</strong>: {p.detail} We built and tuned xle on these, so treat them as direction, not proof.
                  </li>
                  <li>
                    <strong>Right and undamaged</strong>: the benchmark&apos;s checker passes and nothing outside the task&apos;s cells
                    changed. The integrity check is strict: it counts any change outside the scored cells.
                  </li>
                  <li>
                    <strong>Comparison table</strong>: {N.tools.detail} One repeat per tool. Versions and setup are in the source. The
                    open-source tools we tested are the ones in the table; &quot;best&quot; means best among them.
                  </li>
                  <li>
                    <strong>Library chart</strong>: {N.library.files} real-world workbooks, one cell edited and saved by each library, no
                    agent involved. Fully intact means nothing lost or changed outside that cell and the edit opens in LibreOffice. Versions
                    are the ones shown; run of {N.library.date}.
                  </li>
                </ul>
              </div>
              <div>
                <h3>Caveats</h3>
                <ul>
                  <li>
                    xle does not make the agent smarter. Correct answers are a tie: {h.correct.xle.toFixed(0)}% with xle,{' '}
                    {h.correct.usual.toFixed(0)}% with Python + openpyxl. The win is the file: {h.clean.xle}% left clean against{' '}
                    {h.clean.usual}%. In {h.rightButDamagedEveryRepeat} of 300 tasks the usual way got the right answer in every repeat and
                    damaged the file every time.
                  </li>
                  <li>
                    We scored with our own re-implementation of the SpreadsheetBench checker after a LibreOffice recalc, and the prompt
                    names the answer range. These are not leaderboard numbers.
                  </li>
                  <li>Hidden-task numbers use one model: Claude Sonnet through Claude Code.</li>
                  <li>
                    xle runs cost about 40% more per task at list price (${h.costPerTask.xle.toFixed(3)} against $
                    {h.costPerTask.usual.toFixed(3)}): more turns and more input tokens.
                  </li>
                  <li>
                    On Tickmark financial models both arms pass the same {h.tickmark.xle} of {h.tickmark.of} hidden cases.
                  </li>
                  <li>
                    Practice tasks: Opus with the usual tools scored {p.opusUsual}% on a 10-task sample. On plain practice tasks the gap
                    is smaller: Haiku + xle {p.haikuXleSsbv}%, Sonnet usual {p.sonnetUsualSsbv}%.
                  </li>
                  <li>
                    The plugin installs from the public GitHub repo with a prebuilt engine for macOS, Linux and Windows, checked
                    against its SHA-256; no Rust needed.
                  </li>
                </ul>
              </div>
            </div>
            <p className="fine">
              Sources, in the xle repository: benchmark-results.md, agent-eval-arms.md, agent-eval.md, r3-gap.md, bench/RESULTS.md. Every
              number on this page is checked against them in CI.
            </p>
          </div>
        </section>
      </main>

      <footer className="footer">
        <div className="wrap footer-inner">
          <p>
            xle · AGPL-3.0 + commercial
          </p>
          <p className="muted">
            Text animation from <a href="https://reactbits.dev">React Bits</a> by David Haz, MIT + Commons Clause.
          </p>
        </div>
      </footer>
    </>
  );
}
