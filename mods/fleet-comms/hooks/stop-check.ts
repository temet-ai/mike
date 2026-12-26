import type { EngineInterface } from "claude-code";

export type StopVerdict = { decision: "let_through" | "push_back"; reason: string };
export type StopAnswer = StopVerdict | "off" | "unreachable";
export type StopProbe = "active" | "off" | "unreachable";

export type BackgroundCommand = { id: string; command: string };

export function runningCommands(
  tasks: { id: string; type: string; command?: string }[] = [],
): BackgroundCommand[] {
  return tasks
    .filter((task) => task.type === "shell")
    .map((task) => ({ id: task.id, command: task.command ?? "" }));
}

export const STOP_UNREACHABLE =
  "mike did not answer the stop check, so this stop is sent back once. If work is left, go on with it. If the task is done, or you wait for something or are blocked, say which and stop again.";

async function post(
  $: EngineInterface,
  url: string,
  body: Record<string, unknown>,
): Promise<StopAnswer> {
  try {
    const res = await $.http.fetch(url, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    if (!res.ok) return res.status >= 500 ? "unreachable" : "off";
    const parsed = JSON.parse(res.text) as { decision?: string; reason?: string };
    if (parsed.decision === "let_through" || parsed.decision === "push_back") {
      return { decision: parsed.decision, reason: String(parsed.reason ?? "") };
    }
    return "off";
  } catch {
    return "unreachable";
  }
}

function stopFactsUrl(inspect: string, fleet: string, session: string): string {
  return `${inspect}/api/fleets/${fleet}/seats/${session}/stop-facts`;
}

export async function probeStopCheck(
  $: EngineInterface,
  inspect: string,
  fleet: string,
  session: string,
): Promise<StopProbe> {
  const answer = await post($, stopFactsUrl(inspect, fleet, session), { probe: true });
  return typeof answer === "string" ? answer : "active";
}

export async function askStopCheck(
  $: EngineInterface,
  inspect: string,
  fleet: string,
  session: string,
  finalMessage: string | undefined,
  stopHookActive: boolean,
  running: BackgroundCommand[],
): Promise<StopAnswer> {
  return post($, stopFactsUrl(inspect, fleet, session), {
    final_message: finalMessage ?? null,
    stop_hook_active: stopHookActive,
    background_commands: running,
  });
}
