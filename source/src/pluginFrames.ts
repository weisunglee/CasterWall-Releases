import { computed, onBeforeUnmount, onMounted, ref, watch, type Ref } from 'vue'
import { t } from './i18n'

declare global { interface Window { casterFrame?: (request: Record<string, unknown>) => void } }

export interface Frame {
  session:string
  token:string
  owner:string
  title:string
  browse?:boolean
  slot:number
  width:number
  height:number
  restore:boolean
  covered?:boolean
  locked:boolean
}

export function useFrames(positions:Ref<number[]>, slots:Ref<string[]>, layout:Ref<number>, channelLocks:Ref<Set<number>>,
  clipSlot:Readonly<Ref<number>>, running:Readonly<Ref<boolean>>, busy:()=>boolean, notify:(text:string)=>void) {
  const frames = ref(new Map<number,Frame>())
  const at = (slot:number) => frames.value.size ? frames.value.get(positions.value.indexOf(slot)) : undefined
  const locks = computed(() => {
    if (!frames.value.size) return channelLocks.value
    const result = new Set(channelLocks.value)
    for (const [id,frame] of frames.value) if (frame.locked) result.add(positions.value[id])
    return result
  })
  const available = ref(false)
  let hosts = new Set<string>()
  let session = ''
  function open() {
    if (!window.casterFrame || session) return
    session = crypto.randomUUID()
    available.value = true
    window.addEventListener('cw-frame',receive)
    window.casterFrame({action:'open', session})
  }
  function vacant(slot:number) {
    return slot > 0 && slot <= 64 && !slots.value[slot-1] && !locks.value.has(slot) && !at(slot) && clipSlot.value !== slot
  }
  function offer(slot:number, url:string) {
    if (!available.value || !session || !window.casterFrame || running.value || busy() || !vacant(slot) || slot > layout.value || !url.startsWith('https://')) return false
    try {
      if (!hosts.has(new URL(url).hostname)) return false
    } catch { return false }
    window.casterFrame({action:'link',session,slot,url})
    return true
  }
  function receive(event:Event) {
    const detail = (event as CustomEvent).detail
    if (detail.hosts && (detail.remove || detail.session === session)) hosts = new Set(detail.hosts)
    if (detail.remove) {
      if (detail.disabled) available.value = false
      for (const [id,frame] of frames.value) if (frame.owner === detail.remove) frames.value.delete(id)
      return
    }
    if (!session || detail.session !== session) return
    if (typeof detail.covered === 'boolean') {
      for (const frame of frames.value.values()) {
        if (detail.tokens?.includes(frame.token)) frame.covered = detail.covered
      }
      if (!detail.covered) window.dispatchEvent(new Event('cw-frame-visible'))
      return
    }
    if (detail.error === 'link') return notify(t('Use a supported video or live link. Channel and playlist links are not supported.'))
    if (detail.error === 'save') return notify(t('Could not save the player positions.'))
    if (detail.error) return notify(t('The player could not load. Check the link or try another video.'))
    let skipped = false
    for (const item of (detail.items ?? [detail]) as Frame[]) {
      let slot = item.slot
      if (item.restore && !vacant(slot)) slot = slots.value.slice(0,layout.value).findIndex((_,i) => vacant(i+1)) + 1
      if (running.value || busy() || !vacant(slot) || (!item.restore && slot > layout.value)) {
        skipped = true
        window.casterFrame?.({action:'discard',session,token:item.token})
        continue
      }
      frames.value.set(positions.value.indexOf(slot), item)
    }
    if (skipped) notify(t('No empty slot for this player.'))
  }
  const placement = computed(() => Array.from(frames.value, ([id,frame]) => [frame.token,positions.value[id],frame.locked]))
  watch(placement, entries => {
    if (!session) return
    const positions = Object.fromEntries(entries.map(([token,slot]) => [token,slot]))
    const locked = entries.filter(row => row[2]).map(row => row[0])
    window.casterFrame?.({action:'place',session,positions,locked})
  })
  function close(slot:number) {
    if (!locks.value.has(slot)) frames.value.delete(positions.value.indexOf(slot))
  }
  onMounted(() => {
    window.addEventListener('cw-ready',open)
    open()
  })
  onBeforeUnmount(() => {
    window.removeEventListener('cw-ready',open)
    window.removeEventListener('cw-frame',receive)
    if (session) window.casterFrame?.({action:'close',session})
  })
  return {frames,at,locks,offer,close,available}
}
