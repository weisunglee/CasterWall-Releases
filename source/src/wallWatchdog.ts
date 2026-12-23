import { createWatchdogClock } from './watchdogClock'

declare global {
  interface Window { cwWallOccluded?: boolean }
}

export const wallWatchdog = createWatchdogClock(() => performance.now())

function updateVisibility() {
  wallWatchdog.setVisible(document.visibilityState === 'visible' && !window.cwWallOccluded)
}

document.addEventListener('visibilitychange', updateVisibility)
window.addEventListener('cw-wall-occlusion', updateVisibility)
updateVisibility()
