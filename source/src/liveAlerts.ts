import { playerPreferences } from './player'

export interface LiveChannel { broadcaster_id: string; login: string; name: string; avatar: string }
interface Row extends LiveChannel { started_at?: string }
interface Account { owner?: string | null; phase: string; data: { live: Row[] } | null }

let context: AudioContext | undefined

export function chime() {
  try {
    context ??= new AudioContext()
    void context.resume()
    const start = context.currentTime
    for (const [index, frequency] of [880, 1318.5].entries()) {
      const oscillator = context.createOscillator()
      const gain = context.createGain()
      const at = start + index * 0.14
      oscillator.type = 'sine'
      oscillator.frequency.value = frequency
      gain.gain.setValueAtTime(0.0001, at)
      gain.gain.exponentialRampToValueAtTime(0.18, at + 0.02)
      gain.gain.exponentialRampToValueAtTime(0.0001, at + 0.5)
      oscillator.connect(gain).connect(context.destination)
      oscillator.start(at)
      oscillator.stop(at + 0.55)
    }
  } catch {}
}

export function liveAlerts(announce: (channels: LiveChannel[]) => void) {
  const seen = new Map<string, string>()
  let baseline = false
  let owner: string | undefined
  function receive(event: Event) {
    const { phase, data, owner: id } = (event as CustomEvent<Account>).detail
    if (!data || !['in', 'error'].includes(phase)) {
      if (['out', 'removing', 'pending'].includes(phase)) {
        seen.clear()
        baseline = false
      }
      return
    }
    if (phase !== 'in') {
      window.casterAccount?.('livealertinvalidsnapshot')
      return
    }
    const next = id ?? undefined
    if (next !== owner) {
      owner = next
      seen.clear()
      baseline = false
    }
    const started = data.live.filter(row => row.started_at && seen.get(row.broadcaster_id) !== row.started_at)
    for (const row of started) seen.set(row.broadcaster_id, row.started_at!)
    if (!baseline) {
      baseline = true
      window.casterAccount?.('livealertbaseline')
      return
    }
    if (!started.length) {
      window.casterAccount?.('livealertnotransition')
      return
    }
    if (!playerPreferences.value.live_alert) {
      window.casterAccount?.('livealertdisabled')
      return
    }
    announce(started.map(({ broadcaster_id, login, name, avatar }) => ({ broadcaster_id, login, name, avatar })))
    window.casterAccount?.('livealertemitted')
    if (playerPreferences.value.live_sound) chime()
  }
  window.addEventListener('cw-account', receive)
  return () => window.removeEventListener('cw-account', receive)
}
