export interface WhisperTarget {
  actor: string
  recipient: string
  text: string
}

export function openWhisperPanel(actor: string, recipient: string, text: string, detached = false) {
  if (detached) {
    if (!window.casterLiveChat) return false
    window.casterLiveChat({ action: 'openwhisper', actor, recipient, text })
    return true
  }
  return !window.dispatchEvent(new CustomEvent<WhisperTarget>('cw-open-whisper', {
    cancelable: true,
    detail: { actor, recipient, text },
  }))
}
