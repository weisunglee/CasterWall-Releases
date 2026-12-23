import { ref, watch, type Ref } from 'vue'

export interface Raid { id:string; from:string; to:string; timestamp:string; name?:string; skipped?:boolean; asked?:boolean; answered?:boolean; expires?:number }
export interface Invitation { raid:Raid; expires:number }
export type RaidAnswer = 'follow' | 'skip'
export type RaidWithdrawal = { withdraw:string }
export type RaidLimit = { limit:'capacity'|'retry'|null }
export interface RaidWall {
  slots: Ref<string[]>
  locks: Ref<Set<number>>
  layout: Ref<number>
  manual: Ref<string[]>
  running: Readonly<Ref<boolean>>
  changedAt: number[]
  beforeRaid: Map<number,string>
  place: (index:number, login:string) => void
}
export interface RaidHost {
  mode: () => 'auto' | 'ask' | 'off'
  restored: () => boolean
  chat: (from:string, to:string) => void
  answer: (id:string, answer:RaidAnswer) => void
  notify: (text:string, options?:{ status?:string }) => void
  remove: (status:string) => void
  clearPersonal: () => void
  lockedText: (raid:Raid) => string
  text: (raid:Raid) => string
  limit: (kind:'capacity'|'retry') => string
  valid: (login:string) => boolean
  once: (id:string) => string
}

export function useRaids({slots, locks, layout, manual, running, changedAt, beforeRaid, place}: RaidWall, host: RaidHost) {
  const invitations = ref<Invitation[]>([])
  let countdown: ReturnType<typeof setInterval> | undefined
  watch(() => invitations.value.length > 0, active => {
    clearInterval(countdown)
    if (!active) return
    countdown = setInterval(() => {
      const now = Date.now()
      const expired = invitations.value.filter(item => item.expires <= now)
      if (!expired.length) return
      invitations.value = invitations.value.filter(item => !expired.includes(item))
      for (const item of expired) answerRaid(item.raid, 'skip')
    }, 250)
  })
  const seenRaids = new Set<string>()
  function clear() {
    invitations.value = []
    host.remove('raidLimit')
    changedAt.fill(Date.now())
  }
  function reset() {
    host.clearPersonal()
    seenRaids.clear()
    invitations.value = []
  }
  watch(host.mode, clear)
  function skipped(raid:Raid) {
    host.notify(host.lockedText(raid), {status:host.once('lock' + raid.id)})
  }
  function sourceSlot(raid:Raid, locked = false) {
    const at = Date.parse(raid.timestamp)
    if (!Number.isFinite(at) || Math.abs(Date.now()-at) > 60000) return -1
    return slots.value.findIndex((login,i) => i < layout.value && login === raid.from && changedAt[i] <= at &&
      (locks.value.has(i + 1) && !running.value) === locked)
  }
  function dismiss(item:Invitation, follow = false) {
    invitations.value = invitations.value.filter(other => other !== item)
    const followed = follow && item.expires > Date.now()
    if (followed && item.raid.expires === undefined) followRaid(item.raid)
    answerRaid(item.raid, followed ? 'follow' : 'skip')
  }
  function answerRaid(raid:Raid, answer:RaidAnswer) {
    if (raid.asked && typeof raid.id === 'string') host.answer(raid.id, answer)
  }
  function followRaid(raid:Raid) {
    const index = sourceSlot(raid)
    if (index < 0 || host.mode() === 'off') return
    if (!slots.value.slice(0,layout.value).includes(raid.to)) {
      changedAt[index] = Date.parse(raid.timestamp)
      if (!running.value && !beforeRaid.has(index)) beforeRaid.set(index, manual.value[index])
      manual.value[index] = ''
      place(index, raid.to)
    }
    host.chat(raid.from,raid.to)
    host.notify(host.text(raid), {status:host.once(raid.id)})
  }
  function receive(raid:Raid | RaidLimit | RaidWithdrawal) {
    if ('withdraw' in raid) {
      if (invitations.value.some(item => item.raid.id === raid.withdraw)) {
        invitations.value = invitations.value.filter(item => item.raid.id !== raid.withdraw)
      }
      return
    }
    if ('limit' in raid) {
      if (host.mode() === 'off' || !host.restored()) return
      if (!raid.limit) host.remove('raidLimit')
      if (raid.limit === 'capacity') host.notify(host.limit('capacity'), {status:'raidLimit'})
      if (raid.limit === 'retry') host.notify(host.limit('retry'), {status:'raidLimit'})
      return
    }
    if (raid.asked) {
      if (raid.expires !== undefined && host.mode() === 'ask' && raid.expires > Date.now() && host.valid(raid.to)
          && !invitations.value.some(item => item.raid.id === raid.id)) {
        invitations.value.push({raid, expires:raid.expires})
      }
      return
    }
    offerRaid(raid)
  }
  function offerRaid(raid:Raid) {
    const mode = host.mode()
    if (mode === 'off' || !host.restored()) return
    if (!raid.id || seenRaids.has(raid.id) || !raid.to || raid.from === raid.to ||
        !host.valid(raid.to)) return
    const locked = sourceSlot(raid, true) >= 0
    if (raid.skipped) {
      if (locked) skipped(raid)
      return
    }
    const available = sourceSlot(raid) >= 0
    if (!locked && !available) return
    seenRaids.add(raid.id)
    if (seenRaids.size > 512) seenRaids.delete(seenRaids.values().next().value!)
    if (locked && !raid.answered) skipped(raid)
    if (!available) return
    for (const item of invitations.value) {
      if (item.raid.from !== raid.from) continue
      if (Date.parse(item.raid.timestamp) >= Date.parse(raid.timestamp)) return
      dismiss(item)
    }
    if (mode === 'auto' || raid.answered) followRaid(raid)
    else {
      const now = Date.now()
      invitations.value.push({raid, expires:Math.min(now + 30000, Date.parse(raid.timestamp) + 60000)})
    }
  }
  watch([slots,layout,() => [...locks.value]], () => {
    const gone = invitations.value.filter(item => item.raid.expires === undefined && sourceSlot(item.raid) < 0)
    if (!gone.length) return
    invitations.value = invitations.value.filter(item => !gone.includes(item))
  }, {deep:true})
  function stop() {
    clearInterval(countdown)
  }
  return { invitations, dismiss, receive, clear, reset, stop }
}
