// The budgets job's wiring in .github/workflows/ci.yml, read the way GitHub reads it: each
// concurrency group is evaluated for the events that reach it, so a push to main that could
// share a group with the next push — and be replaced while it waits, losing the history it
// saves — fails here, at the workflow and at the job alike.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import { parse } from "yaml";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..", "..");
const WORKFLOW = parse(readFileSync(resolve(ROOT, ".github/workflows/ci.yml"), "utf8"));
const ACTION = "nickderobertis/onebudgetspec-github-action";
// The tag each 1.x release moves; its action.yml saves the base history on a push to the base branch.
const ACTION_RELEASE = "v1";

// GitHub's `github` context for each event the workflow runs on.
function push(sha) {
  return { workflow: WORKFLOW.name, event_name: "push", ref: "refs/heads/main", sha, event: {} };
}
function pullRequest(number, sha) {
  return {
    workflow: WORKFLOW.name,
    event_name: "pull_request",
    ref: `refs/pull/${number}/merge`,
    sha,
    event: { pull_request: { number } },
  };
}

// The subset of GitHub's expression language a concurrency setting uses: `github.*` property
// paths, string and number literals, `==`, `!=`, `&&`, `||` and parentheses, with GitHub's
// truthiness and its `&&`/`||` returning an operand. Anything else is refused, never guessed.
function evaluate(expression, github) {
  const tokens = expression.match(/\s*('(?:[^']|'')*'|\d+|[A-Za-z_][\w.-]*|==|!=|&&|\|\||[()]|\S)/g)
    .map((token) => token.trim());
  let at = 0;
  const peek = () => tokens[at];
  const take = () => tokens[at++];
  const truthy = (value) => value !== "" && value !== 0 && value !== false && value !== null && value !== undefined;
  function primary() {
    const token = take();
    if (token === "(") {
      const value = or();
      assert.equal(take(), ")", `unbalanced parentheses in \`${expression}\``);
      return value;
    }
    if (token.startsWith("'")) return token.slice(1, -1).replaceAll("''", "'");
    if (/^\d+$/.test(token)) return Number(token);
    if (token === "true" || token === "false") return token === "true";
    const [root, ...path] = token.split(".");
    assert.equal(root, "github", `\`${expression}\` reads \`${token}\`, which this test does not model`);
    return path.reduce((value, key) => (value == null ? null : value[key] ?? null), github);
  }
  function comparison() {
    let left = primary();
    while (peek() === "==" || peek() === "!=") {
      const op = take();
      const right = primary();
      left = op === "==" ? left === right : left !== right;
    }
    return left;
  }
  function and() {
    let left = comparison();
    while (peek() === "&&") {
      take();
      const right = comparison();
      left = truthy(left) ? right : left;
    }
    return left;
  }
  function or() {
    let left = and();
    while (peek() === "||") {
      take();
      const right = and();
      left = truthy(left) ? left : right;
    }
    return left;
  }
  const value = or();
  assert.equal(at, tokens.length, `\`${expression}\` has more than this test can read`);
  return value;
}

// A setting's value as GitHub renders it: a lone `${{ }}` keeps its type, embedded ones become text.
function render(setting, github) {
  if (typeof setting !== "string") return setting;
  const whole = setting.match(/^\$\{\{(.*)\}\}$/s);
  if (whole && !whole[1].includes("}}")) return evaluate(whole[1], github);
  return setting.replace(/\$\{\{(.*?)\}\}/gs, (_, expression) => String(evaluate(expression, github) ?? ""));
}

const LEVELS = [
  ["the workflow", () => WORKFLOW.concurrency],
  ["the budgets job", () => WORKFLOW.jobs.budgets.concurrency],
];

for (const [level, concurrency] of LEVELS) {
  describe(`${level}'s concurrency`, () => {
    it("gives each push to main a group of its own, which nothing cancels", () => {
      const first = push("1111111111111111111111111111111111111111");
      const second = push("2222222222222222222222222222222222222222");
      const a = render(concurrency().group, first);
      const b = render(concurrency().group, second);
      assert.notEqual(a, b, `two pushes to main share the group \`${a}\`, so a waiting push can be replaced`);
      assert.equal(render(concurrency()["cancel-in-progress"], first), false);
    });

    it("keeps every push to one pull request in one group", () => {
      const a = render(concurrency().group, pullRequest(7, "3333333333333333333333333333333333333333"));
      const b = render(concurrency().group, pullRequest(7, "4444444444444444444444444444444444444444"));
      const other = render(concurrency().group, pullRequest(8, "4444444444444444444444444444444444444444"));
      assert.equal(a, b, "two pushes to one pull request get different groups");
      assert.notEqual(a, other, "two pull requests share one group");
    });
  });
}

describe("the budgets job", () => {
  const job = WORKFLOW.jobs.budgets;
  const step = job.steps.find((candidate) => candidate.uses?.startsWith(`${ACTION}@`));

  it("runs on every push to main, whatever its predecessors did", () => {
    assert.deepEqual(WORKFLOW.on.push.branches, ["main"]);
    assert.equal(job.if, "always()");
  });

  it(`saves the base history through the action's ${ACTION_RELEASE} release`, () => {
    assert.ok(step, `the budgets job runs no step of ${ACTION}`);
    assert.equal(step.uses, `${ACTION}@${ACTION_RELEASE}`);
    const inputs = step.with ?? {};
    assert.ok(!("collect-only" in inputs), "a collect-only report job is not the required, enforcing check");
    assert.ok(
      !("history-artifact-name" in inputs) || String(inputs["history-artifact-name"]).trim() !== "",
      "an empty history-artifact-name saves no base history",
    );
  });
});

describe("the expression reader", () => {
  it("reads a group by branch as one group for two pushes to main", () => {
    const byBranch = "${{ github.workflow }}-${{ github.ref }}";
    assert.equal(render(byBranch, push("1")), render(byBranch, push("2")));
  });

  it("refuses a context it does not model rather than guessing", () => {
    assert.throws(() => render("${{ inputs.group }}", push("1")), /does not model/);
  });
});
