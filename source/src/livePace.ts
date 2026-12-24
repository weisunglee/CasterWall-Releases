export const SELECTED_FLOOR = 1.2
export const UNSELECTED_FLOOR = 3.5
export const CROWDED_FLOOR = 5
export const MAX_FLOOR = 6
export const PACED_STREAMS = 16
export const DWELL = 3000
export const GRACE = 4500
export const SETTLE = 1500
export const LINGER_SLOTS = 2
export const LINGER_LIMIT = 120000
export const RESUME_BUFFER = 2
export const MAX_BEHIND = 18
const LIVE_STEP = 0.25
const LOAD_STEP = 0.25
const LOAD_STEP_MIN = 16384
const STALL_STEP = 0.6
const STALL_MARGIN = 0.3
const EASE_STEP = 0.3
const EASE_SHARE = 3
const CALM = 120000
export const SKIP_OVER = 3
const SPEED_OVER = 1
const SPEED_UNTIL = 0.05
const SLOW_UNDER = 0.5
const SLOW_UNTIL = 0.1
const SLOW_AFTER = 10000
export const FAST = 1.1
export const SLOW = 0.95
const HEADROOM = 0.7
const BREAK = 'stitched-ad'
const AHEAD = 'ahead'

export interface Advice { rate: number; skip: number }
export interface Progress { rate: number; ready: boolean }

export function announcesBreak(ranges: Record<string, { class?: string } | undefined> | undefined) {
  for (const id in ranges) if (ranges[id]?.class?.includes(BREAK)) return true
  return false
}

export function listsAhead(fragments: { title?: string | null }[] | undefined) {
  return !!fragments?.length && fragments[fragments.length - 1].title === AHEAD
}

export function finishedEnd(fragments: { title?: string | null; end: number }[] | undefined) {
  if (!fragments) return undefined
  for (let index = fragments.length - 1; index >= 0; index--) {
    if (fragments[index].title !== AHEAD) return fragments[index].end
  }
  return undefined
}

export function dateAt(fragments: { title?: string | null; start: number; programDateTime: number | null }[] | undefined,
  time: number) {
  if (!fragments) return null
  for (let index = fragments.length - 1; index >= 0; index--) {
    const { title, start, programDateTime } = fragments[index]
    if (title !== AHEAD && start <= time && typeof programDateTime === 'number') return programDateTime + (time - start) * 1000
  }
  return null
}

export function liveTarget(position: number, spare: number, sync: number | null | undefined,
  finished: number | undefined, floor: number) {
  const edge = typeof sync === 'number' && Number.isFinite(sync) ? sync : -Infinity
  const target = Math.max(finished === undefined ? edge : Math.min(edge, finished - floor), position + spare)
  return target > position + LIVE_STEP ? target : undefined
}

export function leaveTarget(period = 2) {
  return period * 1.5 + 0.9
}

export function lingerTarget(period = 2, floor = UNSELECTED_FLOOR) {
  return Math.max(leaveTarget(period), floor + period + 0.3)
}

export function pauseAllowance(period = 2) {
  return (period * 2 + 2) * 1000
}

export function loadStep(limit: number | undefined, bitrate: number | undefined) {
  if (typeof limit !== 'number' || !Number.isFinite(limit) || !(typeof bitrate === 'number' && bitrate > 0)) return limit
  return Math.min(limit, Math.max(LOAD_STEP_MIN, Math.round(bitrate / 8 * LOAD_STEP)))
}

export function strained(estimate: number | undefined, bitrate: number | undefined) {
  return !(typeof estimate === 'number' && typeof bitrate === 'number' && estimate * HEADROOM >= bitrate)
}

export function createLingerPool(limit: number) {
  const held: (() => void)[] = []
  return {
    join(evict: () => void) {
      held.push(evict)
      if (held.length > limit) held.shift()!()
    },
    leave(evict: () => void) {
      const index = held.indexOf(evict)
      if (index >= 0) held.splice(index, 1)
    },
    size: () => held.length,
  }
}

export const lingerPool = createLingerPool(LINGER_SLOTS)

export function createLivePace() {
  let raise = 0
  let settled = 0
  let since = -1
  let stallAt = -1
  let under = -1
  let pace: 'steady' | 'fast' | 'slow' = 'steady'
  let marks: [number, number][] = []

  const floor = (base: number) => Math.min(MAX_FLOOR, base + raise)
  const rate = () => pace === 'fast' ? FAST : pace === 'slow' ? SLOW : 1

  function restart() {
    marks = []
    since = -1
    under = -1
  }

  function reset() {
    restart()
    pace = 'steady'
  }

  function mark(now: number, ahead: number, period: number) {
    const span = Math.max(4, period * 2 + 0.5) * 1000
    if (since < 0) since = now
    if (!settled) settled = now
    marks.push([now, ahead])
    while (marks.length && marks[0][0] < now - span) marks.shift()
    if (raise > 0 && now - settled >= CALM) {
      raise = Math.max(0, raise - Math.max(EASE_STEP, raise / EASE_SHARE))
      settled = now
    }
    return now - since >= span ? Math.min(...marks.map(entry => entry[1])) : null
  }

  function sample(now: number, ahead: number, base: number, period = 2, whole = false): Advice {
    const lowest = mark(now, ahead, period)
    if (lowest === null) return { rate: whole && pace === 'fast' ? 1 : rate(), skip: 0 }
    const over = lowest - floor(base)
    if (!whole && over > SKIP_OVER) {
      reset()
      return { rate: 1, skip: over }
    }
    const below = over < (pace === 'slow' ? -SLOW_UNTIL : -SLOW_UNDER)
    if (!below) under = -1
    else if (under < 0) under = now
    pace = !whole && over > (pace === 'fast' ? SPEED_UNTIL : SPEED_OVER) ? 'fast'
      : below && (pace === 'slow' || now - under >= SLOW_AFTER) ? 'slow' : 'steady'
    return { rate: rate(), skip: 0 }
  }

  function build(now: number, ahead: number, target: number, period = 2): Progress {
    const lowest = mark(now, ahead, period)
    const ready = lowest !== null && lowest >= target
    pace = (lowest ?? ahead) < target ? 'slow' : 'steady'
    return { rate: rate(), ready }
  }

  function surplus(now: number, base: number, period = 2) {
    const span = Math.max(4, period * 2 + 0.5) * 1000
    if (since < 0 || now - since < span || !marks.length) return null
    return Math.min(...marks.map(entry => entry[1])) - floor(base)
  }

  function stalled(now: number) {
    if (stallAt < 0) stallAt = now
    reset()
  }

  function recovered(now: number) {
    if (stallAt < 0) return
    raise = Math.min(MAX_FLOOR, raise + Math.max(STALL_STEP, (now - stallAt) / 1000 + STALL_MARGIN))
    settled = now
    stallAt = -1
  }

  function forgive() {
    stallAt = -1
  }

  function clear() {
    raise = 0
    settled = 0
    stallAt = -1
    reset()
  }

  return { sample, build, surplus, stalled, recovered, forgive, restart, reset, clear, floor }
}
