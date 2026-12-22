// Settings > Usage: what the agents spent over every granted project, per subscription, harness
// and model, from `api/usage` (summed in Rust, `wsx_core::usage::report`), with Claude's limit
// windows (docs/web-client-tasks.md "Usage").
import { api, messageOf } from "./api.js";
import { html, plural, useCoalescedLoad, useEffect, useState } from "./lib.js";

/** @typedef {import("../web-types/replies").UsageReport} Report */
/** @typedef {import("../web-types/replies").UsageSum} Sum */

const usd = (micro) => `$${(micro / 1e6).toFixed(2)}`;
// "950", "12k", "1.2M".
const tokens = (count) => count < 1e3 ? String(count) : count < 1e6 ? `${Math.floor(count / 1e3)}k` : `${(count / 1e6).toFixed(1)}M`;
/** @param {Sum} sum */
const allTokens = (sum) => sum.input_tokens + sum.cache_read_tokens + sum.cache_creation_tokens + sum.output_tokens;

const PERIODS = [[1, "Today"], [7, "7 days"], [30, "30 days"]];
// What the bars, the legend and the model table count; a Claude plan's or a local model's cost
// says less than its tokens.
const METRICS = {
  cost: { label: "Cost", format: usd, day: "cost", of: (/** @type {Sum} */ sum) => sum.cost_micro_usd },
  tokens: { label: "Tokens", format: tokens, day: "tokens", of: allTokens },
};
const WINDOW_NAMES = { five_hour: "5 hours", seven_day: "7 days" };
const TONES = { rejected: "danger", allowed_warning: "attention", warning: "attention" };
const ADAPTERS = { claude: "Claude Code", pi: "Pi", opencode: "OpenCode" };
const at = (ms) => new Date(ms).toLocaleString(undefined, { weekday: "short", hour: "2-digit", minute: "2-digit" });

// One choice among a few, as a row of pressed buttons.
const Choice = ({ label, items, value, onChange }) => html`
  <div class="segmented" role="group" aria-label=${label}>
    ${items.map(([key, name]) => html`<button key=${key} type="button" class="button button-quiet button-sm" aria-pressed=${value === key} onClick=${() => onChange(key)}>${name}</button>`)}
  </div>`;

// Claude's limit windows: one meter each, its used share, a status word while it warns or
// refuses, and its reset. The record changes only when wsx runs a Claude turn.
function Limits({ limits }) {
  return limits.map((limit) => html`
    <section key=${limit.subscription} class="usage-limits" aria-label="Usage limit">
      ${limit.windows.map((window) => {
        const name = WINDOW_NAMES[window.kind] ?? window.kind.replaceAll("_", " ");
        const used = window.utilization == null ? null : Math.round(window.utilization * 100);
        const tone = TONES[window.status];
        return html`
          <div key=${window.kind} class="usage-meter" role="meter" aria-label=${`Claude ${name}`} aria-valuemin="0" aria-valuemax="100"
            aria-valuenow=${used ?? undefined} aria-valuetext=${used == null ? "unknown" : `${used}%${tone ? ` ${window.status}` : ""}`} data-tone=${tone}>
            <span class="usage-meter-name">${name}</span>
            <span class="usage-meter-resets">resets ${at(window.resets_ms)}</span>
            <span class="usage-meter-used">${used == null ? "-" : `${used}%`}${tone ? html` <span>${window.status.replace("allowed_", "")}</span>` : ""}</span>
            <span class="usage-meter-track"><i style=${{ width: `${Math.min(100, Math.max(0, used ?? 0))}%` }}></i></span>
          </div>`;
      })}
      <p class="note">As of ${at(limit.as_of_ms)}, Claude's last turn in wsx</p>
    </section>`);
}

// The period's spend in one bar and a legend, then one bar per day, newest first, on one
// scale: each stacked by model in `series` order (the theme's series colors).
function Days({ usage, metric }) {
  const amounts = usage.series.map((_, index) => usage.daily.reduce((total, day) => total + day[metric.day][index], 0));
  const total = amounts.reduce((sum, amount) => sum + amount, 0);
  const most = Math.max(1, ...usage.daily.map((day) => day[metric.day].reduce((sum, amount) => sum + amount, 0)));
  const bar = (parts, share) => html`
    <span class="usage-track"><span class="usage-bar" style=${{ width: `${share}%` }}>
      ${parts.map((amount, index) => amount > 0 && html`<i key=${index} data-series=${index + 1} title=${`${usage.series[index].label} ${metric.format(amount)}`} style=${{ flexGrow: amount }}></i>`)}
    </span></span>`;
  if (!total) return html`<p class="note">No ${metric.label.toLowerCase()} in this period</p>`;
  return html`
    <ul class="usage-legend" aria-label="Models">
      ${usage.series.map((each, index) => html`<li key=${each.key}><i data-series=${index + 1}></i><span class="usage-name">${each.label}</span><span class="usage-amount">${metric.format(amounts[index])} ${Math.round((100 * amounts[index]) / total)}%</span></li>`)}
    </ul>
    ${usage.days > 1 && html`
      <ul class="usage-days" aria-label=${`${metric.label} per day`}>
        ${usage.daily.map((day) => {
          const sum = day[metric.day].reduce((all, amount) => all + amount, 0);
          return html`
            <li key=${day.day_ms} class="usage-day" data-empty=${sum ? undefined : ""}>
              <span class="usage-date">${new Date(day.day_ms).toLocaleDateString(undefined, { weekday: "short", day: "numeric" })}</span>
              ${bar(day[metric.day], (100 * sum) / most)}
              <span class="usage-cost">${metric.format(sum)}</span>
            </li>`;
        })}
      </ul>`}`;
}

// Each harness and model: Front and companions (Lead) apart from workstream workers.
function Models({ usage, metric }) {
  if (!usage.models.length) return null;
  return html`
    <div class="table-wrap usage-table"><table aria-label="Per harness and model">
      <thead><tr><th scope="col">Model</th><th scope="col" data-align="right">Lead</th><th scope="col" data-align="right">Workers</th><th scope="col" data-align="right">${metric.label}</th></tr></thead>
      <tbody>${usage.models.map((row) => {
        const turns = row.lead.turns + row.workers.turns;
        return html`
          <tr key=${`${row.adapter}/${row.model}`}>
            <th scope="row"><span class="usage-model">${row.model}</span><span class="usage-harness">${ADAPTERS[row.adapter] ?? row.adapter}, ${plural(turns, "turn")}</span></th>
            <td data-align="right">${metric.format(metric.of(row.lead))}</td>
            <td data-align="right">${metric.format(metric.of(row.workers))}</td>
            <td data-align="right">${metric.format(metric.of(row.lead) + metric.of(row.workers))}</td>
          </tr>`;
      })}</tbody>
    </table></div>`;
}

const Projects = ({ projects }) => projects.length > 1 && html`
  <div class="table-wrap usage-table"><table aria-label="Cost per project">
    <thead><tr><th scope="col">Project</th><th scope="col" data-align="right">Cost</th></tr></thead>
    <tbody>${projects.map((row) => html`<tr key=${row.name}><th scope="row">${row.name}</th><td data-align="right">${usd(row.cost_micro_usd)}</td></tr>`)}</tbody>
  </table></div>`;

export function Usage() {
  const [days, setDays] = useState(7);
  const [subscription, setSubscription] = useState("");
  const [metric, setMetric] = useState("cost");
  /** @type {State<Report | null>} */
  const [usage, setUsage] = useState(null);
  const [error, setError] = useState("");
  const load = useCoalescedLoad(async (current) => {
    const value = await api("api/usage", { query: { days, subscription: subscription || undefined } });
    if (current()) setUsage(value), setError("");
  }, (failure) => setError(messageOf(failure)), [days, subscription]);
  useEffect(() => { load(); }, [days, subscription]);
  if (!usage) return error ? html`<p class="error" role="alert">${error}</p>` : html`<p class="empty">Loading usage</p>`;
  const tabs = [["", "All"], ...usage.subscriptions.map((tab) => [tab.id, tab.label])];
  // ^ The chosen tab stays when the period holds none of its turns.
  if (subscription && !tabs.some(([id]) => id === subscription)) tabs.push([subscription, subscription]);
  const chosen = METRICS[metric];
  const claude = subscription === "claude";
  return html`
    <div class="usage">
      ${error && html`<p class="error" role="alert">${error}</p>`}
      ${tabs.length > 1 ? html`<${Choice} label="Subscription" items=${tabs} value=${subscription} onChange=${setSubscription} />` : null}
      <${Limits} limits=${usage.limits} />
      ${claude && !usage.limits.length && html`<p class="note">No current limit record. wsx reads it at each Claude turn it runs.</p>`}
      <div class="usage-choices">
        <${Choice} label="Period" items=${PERIODS} value=${days} onChange=${setDays} />
        <${Choice} label="Measure" items=${Object.entries(METRICS).map(([key, each]) => [key, each.label])} value=${metric} onChange=${setMetric} />
      </div>
      <dl class="usage-totals">
        <div><dt>${chosen.label}</dt><dd>${chosen.format(chosen.of(usage.total))}</dd></div>
        <div><dt>Lead</dt><dd>${chosen.format(chosen.of(usage.lead))}</dd></div>
        <div><dt>Workers</dt><dd>${chosen.format(chosen.of(usage.workers))}</dd></div>
        <div><dt>Turns</dt><dd>${usage.total.turns}</dd></div>
      </dl>
      ${usage.total.turns ? html`
        <${Days} usage=${usage} metric=${chosen} />
        <${Models} usage=${usage} metric=${chosen} />
        <${Projects} projects=${usage.projects} />` : html`<p class="note">No agent turns in this period</p>`}
    </div>`;
}
