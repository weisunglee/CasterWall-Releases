const RESUME_GRACE = 4000
const WATCHDOG_LIMIT = 18000

export function createWatchdogClock(readTime: () => number) {
  let excluded = 0
  let suspendedAt: number | undefined
  let resumeAt: number | undefined

  function now() {
    const time = readTime()
    if (resumeAt !== undefined && suspendedAt !== undefined && time >= resumeAt) {
      excluded += resumeAt - suspendedAt
      suspendedAt = resumeAt = undefined
    }
    return (suspendedAt ?? time) - excluded
  }

  return {
    now,
    setVisible(visible: boolean) {
      now()
      if (!visible) {
        suspendedAt ??= readTime()
        resumeAt = undefined
      } else if (suspendedAt !== undefined) {
        resumeAt ??= readTime() + RESUME_GRACE
      }
    },
    expired(since: number) {
      const time = now()
      return suspendedAt === undefined && time - since > WATCHDOG_LIMIT
    },
  }
}
