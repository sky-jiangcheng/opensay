/**
 * 判定（verdict）的唯一来源是 Rust 后端。
 *
 * ADR-1：前端只镜像类型与呈现，不重算打分判定。
 * - 实时路径：取状态机最后一次 `apply_score` 转移上的 `verdict`。
 * - 历史路径：取落库的 `ScoreRecord.verdict`。
 */
import type {
  MachineSnapshot,
  ScoreRecord,
  ScoreReport,
  Transition,
  Verdict,
} from '../types/desktop';

/** 状态机快照里最后一次打分转移（`apply_score`）；没有则返回 null。 */
export function lastScoreTransition(
  snapshot: MachineSnapshot | null | undefined,
): Transition | null {
  const history = snapshot?.history ?? [];
  for (let i = history.length - 1; i >= 0; i -= 1) {
    const item = history[i];
    if (item.action === 'apply_score') return item;
  }
  return null;
}

/** 后端给出的权威判定；没有打分转移时返回 null。 */
export function authoritativeVerdict(
  snapshot: MachineSnapshot | null | undefined,
): Verdict | null {
  return lastScoreTransition(snapshot)?.verdict ?? null;
}

/**
 * 是否为「最佳努力放行」。
 *
 * 后端在次数用尽且未达标时会放行到本轮完成，但判定仍是「需要修改」，
 * 因此「已放行 + 仍需修改」就是放行的判据。
 */
export function wasReleased(snapshot: MachineSnapshot | null | undefined): boolean {
  const transition = lastScoreTransition(snapshot);
  return (
    transition?.to === 'turn_complete' && transition.verdict === 'needs_correction'
  );
}

/** 历史打分记录 → 展示用报告；判定直接用后端落库的 verdict。 */
export function reportFromScore(score: ScoreRecord): {
  report: ScoreReport;
  verdict: Verdict;
} {
  return {
    report: {
      dimensions: score.dimensions,
      total: score.total,
      comments: [],
      // 升级表达随打分一起落库：旧记录里也能照抄当时那句更好的说法。
      upgrade: score.upgrade ?? null,
      alternatives: score.alternatives ?? [],
    },
    verdict: score.verdict,
  };
}
