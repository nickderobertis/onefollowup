// Throwaway spike: render each fixture the way GitHub shows it and screenshot it.
// Run: `bun install && node capture.mjs` (writes every images/*.png); name images to capture only those.
import { readFileSync, mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { marked } from "marked";
import { chromium } from "playwright";

const here = new URL(".", import.meta.url).pathname;
const require = createRequire(import.meta.url);
const css = readFileSync(require.resolve("github-markdown-css/github-markdown-light.css"), "utf8");

const views = [
  { file: "1-plan.md", out: "plan-md.png", frame: "file", title: ".onefollowup/groom/groom-20261211T090000000Z/plan.md" },
  { file: "2-close-fix-check.md", out: "close-fix-check.png", frame: "comment", title: "Checkout redirect e2e test fails intermittently", ref: "example/web-app#88", state: "Closed" },
  { file: "3-reopen-regressed.md", out: "reopen-regressed.png", frame: "comment", title: "Queue consumer test times out under load", ref: "example/sync-engine#371", state: "Open" },
  { file: "4-new-evidence.md", out: "new-evidence.png", frame: "comment", title: "Rate limiter counts retries against the caller's quota", ref: "example/api-gateway#144", state: "Open" },
  { file: "5-cause-rechecked.md", out: "cause-rechecked.png", frame: "comment", title: "Lease renewals race worker shutdown", ref: "example/sync-engine#350", state: "Closed" },
];

const chrome = `
body { margin: 0; padding: 24px; background: #fff; font-family: -apple-system, "Segoe UI", Helvetica, Arial, sans-serif; color: #1f2328; width: 880px; }
.box { border: 1px solid #d1d9e0; border-radius: 6px; overflow: hidden; }
.head { background: #f6f8fa; border-bottom: 1px solid #d1d9e0; padding: 8px 16px; font-size: 14px; }
.markdown-body { padding: 16px 24px; font-size: 14px; }
.issue { font-size: 26px; margin: 0 0 8px; font-weight: 400; }
.issue span { color: #59636e; font-weight: 300; }
.state { display: inline-block; color: #fff; border-radius: 2em; padding: 4px 12px; font-size: 13px; font-weight: 600; margin-bottom: 16px; }
.Open { background: #1f883d; } .Closed { background: #8250df; }
.row { display: flex; gap: 12px; } .avatar { width: 40px; height: 40px; border-radius: 50%; background: #6e7781; flex: none; }
`;

function page(view, md) {
  const body = `<div class="markdown-body">${marked.parse(md)}</div>`;
  if (view.frame === "file") {
    return `<div class="box"><div class="head"><b>${view.title}</b></div>${body}</div>`;
  }
  return `<h1 class="issue">${view.title} <span>${view.ref}</span></h1>
<div class="state ${view.state}">${view.state}</div>
<div class="row"><div class="avatar"></div><div class="box" style="flex:1">
<div class="head"><b>onefollowup-bot</b> commented on Dec 11, 2026</div>${body}</div></div>`;
}

mkdirSync(`${here}images`, { recursive: true });
const browser = await chromium.launch();
const tab = await browser.newPage({ viewport: { width: 928, height: 400 }, deviceScaleFactor: 2 });
const only = process.argv.slice(2);
for (const view of views.filter((v) => only.length === 0 || only.includes(v.out))) {
  const md = readFileSync(`${here}fixtures/${view.file}`, "utf8");
  await tab.setContent(`<!doctype html><html><head><meta charset="utf-8"><style>${css}${chrome}</style></head><body>${page(view, md)}</body></html>`);
  await tab.screenshot({ path: `${here}images/${view.out}`, fullPage: true });
}
await browser.close();
