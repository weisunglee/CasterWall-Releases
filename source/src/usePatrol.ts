import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'
import { channelUrl, compactOrder, swapWithFirst, parseChannel, playerKeys, rememberChannels, restore, restoreLargerSlot, type TileAudio, type Group, type SavedWall } from './wall'
import { masterMuted, masterVolume, playerPreferences, switchingWall } from './player'
import { zoomed } from './playback'

type Wall = ReturnType<typeof restore>
type Player = {id:number; login:string; key:string}

export function usePatrol(initial: Wall) {
  const layout = ref(initial.layout)
  const largerSlot = ref(initial.largerSlot)
  const tileAudio = ref(initial.audio)
  const channelAudio = ref(initial.channelAudio)
  const slots = ref(initial.slots)
  const locks = ref(initial.locks)
  const savedSlots = ref([...initial.slots])
  const beforeRaid = new Map<number,string>()
  const manual = ref(initial.manual)
  const positions = ref(initial.slots.map((_,i) => i+1))
  const groups = ref(initial.groups)
  const seconds = ref(initial.seconds)
  const changedAt = Array<number>(64).fill(Date.now())
  masterMuted.value = initial.masterMuted
  masterVolume.value = initial.masterVolume

  const index = ref(-1)
  const current = computed(() => groups.value[index.value])
  const running = computed(() => index.value >= 0)
  const byChannel = computed(() => playerPreferences.value.native && playerPreferences.value.volume_follow === 'channel')
  const paused = ref(false)
  const remaining = ref(0)
  const groupMuted = ref(false)
  const pool = ref<Player[]>([])
  const silent = {volume:0,previous:1,muted:true}
  let original: {wall:SavedWall; slots:string[]; manual:string[]} | undefined
  let timer: ReturnType<typeof setInterval> | undefined
  let deadline = 0
  let transition = 0
  let nextId = 64
  let wanted = new Set<string>()
  let pausedFor = 0

  const patrolAudio = ref<TileAudio[]>([])
  watch([byChannel, running, tileAudio, channelAudio, () => slots.value.slice()], () => {
    if (!byChannel.value) return
    if (!running.value) {
      rememberChannels(channelAudio.value, slots.value, tileAudio.value)
      return
    }
    patrolAudio.value = tileAudio.value.map((preset,i) => {
      const remembered = channelAudio.value.get(slots.value[i])
      if (!remembered) return {...preset}
      return {...remembered, muted: preset.muted || remembered.muted}
    })
  }, {immediate:true})

  const audio = computed(() => {
    if (!byChannel.value) return tileAudio.value
    if (running.value) return patrolAudio.value
    return slots.value.map((login,i) => channelAudio.value.get(login) ?? tileAudio.value[i])
  })

  function setTileVolume(index:number, volume:number) {
    const next = {volume, muted:volume === 0, previous:volume || audio.value[index].previous}
    if (!byChannel.value) tileAudio.value[index] = next
    else if (slots.value[index]) {
      rememberChannels(channelAudio.value, slots.value, tileAudio.value)
      channelAudio.value.set(slots.value[index], next)
    }
  }

  function setPatrolVolume(slot:number, volume:number) {
    const preset = current.value
    const login = slots.value[slot - 1]
    if (!preset || !login || !Number.isFinite(volume) || volume < 0 || volume > 1) return
    const stored = tileAudio.value[slot - 1]
    const level = {volume, previous:volume || audio.value[slot - 1].previous}
    Object.assign(stored, level)
    if (volume > 0 && !playerPreferences.value.audio_follows_selection) stored.muted = false
    const presetAudio = preset.audio[slot - 1]
    if (presetAudio) {
      Object.assign(presetAudio, level)
      if (volume > 0 && !playerPreferences.value.audio_follows_selection) presetAudio.muted = false
    }
    if (byChannel.value) {
      const remembered = channelAudio.value.get(login)
      channelAudio.value.set(login, {...level, muted:remembered?.muted ?? false})
      slots.value.forEach((other,i) => {
        if (other === login) Object.assign(patrolAudio.value[i], level)
      })
    }
  }

  function toggleLock(index:number) {
    if (running.value || !slots.value[index]) return
    if (locks.value.delete(index + 1)) return
    savedSlots.value[index] = slots.value[index]
    beforeRaid.delete(index)
    locks.value.add(index + 1)
  }

  function followRaid(index:number, login:string) {
    if (!running.value && locks.value.has(index + 1)) return
    const previous = audio.value
    slots.value[index] = login
    if (byChannel.value && !running.value) rememberChannels(channelAudio.value, slots.value, previous)
  }

  function saved(): SavedWall {
    if (original) return {...original.wall, groups:groups.value, channelAudio:Object.fromEntries(channelAudio.value)}
    const wall = {largerSlot:largerSlot.value, layout:layout.value, locks:locks.value.size ? [...locks.value] : undefined, urls:savedSlots.value.map(channelUrl), audio:tileAudio.value,
      channelAudio:Object.fromEntries(channelAudio.value),
      manual:manual.value.map((level,i) => beforeRaid.get(i) ?? level)}
    return {...wall, masterMuted:masterMuted.value, groups:groups.value, seconds:seconds.value}
  }

  function setVolume(value:number) {
    if (value > 0) masterVolume.value = value
    masterMuted.value = value === 0
    groupMuted.value = false
    if (original) original.wall.masterMuted = masterMuted.value
  }

  function reorderSlots({destination, reorder}: ReturnType<typeof swapWithFirst>) {
    positions.value = positions.value.map(slot => destination[slot - 1] + 1)
    if (locks.value.size) locks.value = new Set([...locks.value].map(slot => destination[slot - 1] + 1))
    const raids = [...beforeRaid]
    beforeRaid.clear()
    for (const [i, level] of raids) beforeRaid.set(destination[i], level)
    changedAt.splice(0, changedAt.length, ...reorder(changedAt))
    tileAudio.value = reorder(tileAudio.value)
    manual.value = reorder(manual.value)
    slots.value = reorder(slots.value)
    savedSlots.value = reorder(savedSlots.value)
  }

  function resize(size: number, occupied = slots.value, locked = locks.value) {
    const plan = !running.value && size < layout.value && compactOrder(occupied, layout.value, locked)
    if (!running.value) largerSlot.value = restoreLargerSlot(size, largerSlot.value)
    if (plan) reorderSlots(plan)
    layout.value = size
    return !!plan
  }

  function snapshot(name:string, audioSlot?:number, count = layout.value): Group {
    return {name,audioSlot,largerSlot:largerSlot.value,layout:count, masterMuted:masterMuted.value, urls:slots.value.slice(0,count).map(channelUrl),
      audio:audio.value.slice(0,count).map(slot => ({...slot})), manual:manual.value.slice(0,count)}
  }

  function apply(wall:Wall) {
    changedAt.fill(Date.now())
    layout.value = wall.layout
    slots.value = wall.slots
    tileAudio.value = wall.audio
    manual.value = wall.manual
  }

  function hydrate(wall:Wall) {
    largerSlot.value = wall.largerSlot
    locks.value = wall.locks
    channelAudio.value = wall.channelAudio
    apply(wall)
    savedSlots.value = [...wall.slots]
    masterMuted.value = wall.masterMuted
    masterVolume.value = wall.masterVolume
    groups.value = wall.groups
    seconds.value = wall.seconds
  }

  function load(wall:Wall, protectedSlots = locks.value) {
    largerSlot.value = wall.largerSlot
    silence()
    const locked = [...protectedSlots].filter(slot => slot <= wall.layout)
    if (locked.length) {
      const occupied = new Set(locked.map(slot => slots.value[slot - 1]))
      const displaced = []
      const free = []
      for (let i = 0; i < wall.layout; i++) {
        const login = wall.slots[i]
        if (protectedSlots.has(i + 1)) {
          if (login) displaced.push({login, audio:wall.audio[i], manual:wall.manual[i]})
        } else if (!login || occupied.has(login)) {
          wall.slots[i] = wall.manual[i] = ''
          free.push(i)
        }
      }
      for (let i = 0; i < wall.layout; i++) {
        if (!protectedSlots.has(i + 1)) occupied.add(wall.slots[i])
      }
      for (const entry of displaced) {
        if (occupied.has(entry.login)) continue
        const index = free.shift()
        if (index === undefined) break
        occupied.add(entry.login)
        wall.slots[index] = entry.login
        wall.audio[index] = entry.audio
        wall.manual[index] = entry.manual
      }
    }
    for (let i = 0; i < 64; i++) {
      if (i < wall.layout && !protectedSlots.has(i + 1)) continue
      wall.slots[i] = slots.value[i]
      wall.audio[i] = tileAudio.value[i]
      wall.manual[i] = manual.value[i]
    }
    if (byChannel.value) {
      rememberChannels(channelAudio.value, wall.slots, wall.audio)
      wall.audio = tileAudio.value
    }
    for (let i = 0; i < wall.layout; i++) beforeRaid.delete(i)
    savedSlots.value.splice(0,wall.layout,...wall.slots.slice(0,wall.layout))
    masterMuted.value = masterMuted.value || wall.masterMuted
    apply(wall)
  }

  const leasedPlacement = ref<{index:number; login:string; layout:number}>()
  const displayLayout = computed(() => leasedPlacement.value?.layout ?? layout.value)
  const tiles = computed(() => {
    const visible = slots.value.slice(0,displayLayout.value)
    const placement = leasedPlacement.value
    if (placement) visible[placement.index] = placement.login
    const keys = playerKeys(visible)
    const order = new Map(keys.map((key,i) => [key,i+1]))
    const players = running.value ? pool.value : positions.value.flatMap((slot,id) =>
      slot <= layout.value || slot - 1 === placement?.index ? [{id,login:visible[slot-1],key:keys[slot-1]}] : [])
    return players.map(({id,login,key}) => {
      const slot = order.get(key) ?? 0
      return {id,login,slot,retained:id < positions.value.length,audio:audio.value[slot-1] ?? silent}
    })
  })

  function reserve(logins:string[]) {
    const keys = new Set(pool.value.map(p => p.key))
    playerKeys(logins).forEach((key,i) => {
      if (!keys.has(key)) pool.value.push({key,login:logins[i],id:nextId++})
    })
  }

  function silence() {
    const token = ++transition
    switchingWall.value = true
    if (document.fullscreenElement) void document.exitFullscreen().catch(() => {})
    zoomed.value = undefined
    nextTick(() => {
      if (token === transition) switchingWall.value = false
    })
  }

  function show(next:number) {
    silence()
    index.value = (next + groups.value.length) % groups.value.length
    const wall = restore(current.value, true)
    groupMuted.value = wall.masterMuted
    apply(wall)
    remaining.value = seconds.value
    pausedFor = seconds.value * 1000
    deadline = performance.now() + pausedFor
  }

  function start() {
    if (!groups.value.length || running.value) return
    original = {wall:saved(),slots:[...slots.value],manual:[...manual.value]}
    const lists = groups.value.map(group => group.urls.map(parseChannel))
    const keys = playerKeys(slots.value.slice(0,layout.value))
    wanted = new Set([...keys,...lists.flatMap(playerKeys)])
    pool.value = tiles.value.map(({id,login,slot}) => ({id,login,key:keys[slot-1]}))
    lists.forEach(reserve)
    paused.value = false
    show(0)
    timer = setInterval(() => {
      if (paused.value) return
      remaining.value = Math.ceil((deadline - performance.now()) / 1000)
      if (remaining.value <= 0) show(index.value+1)
    }, 200)
  }

  function pause() {
    paused.value = !paused.value
    if (paused.value) pausedFor = Math.max(0,deadline-performance.now())
    else deadline = performance.now() + pausedFor
  }

  function clearMovedSlot(index: number, login: string) {
    if (!original || locks.value.has(index + 1) || original.slots[index] !== login) return
    original.slots[index] = ''
    original.manual[index] = ''
    if (parseChannel(original.wall.urls[index]) === login) {
      original.wall.urls[index] = ''
      if (original.wall.manual) original.wall.manual[index] = ''
    }
    if (savedSlots.value[index] === login) savedSlots.value[index] = ''
  }

  function stop() {
    if (!original) return
    clearInterval(timer)
    silence()
    index.value = -1
    groupMuted.value = false
    masterMuted.value = original.wall.masterMuted
    wanted.clear()
    pool.value = []
    apply({...restore(original.wall),slots:original.slots, manual:original.manual})
    original = undefined
  }

  watch(slots, () => {
    if (!running.value) return
    const visible = slots.value.slice(0,layout.value)
    const active = new Set(playerKeys(visible))
    pool.value = pool.value.filter(player => wanted.has(player.key) || active.has(player.key))
    reserve(visible)
  }, {deep:true})
  onBeforeUnmount(() => {
    clearInterval(timer)
    switchingWall.value = false
  })
  return {leasedPlacement,displayLayout,layout,largerSlot,locks,toggleLock,clearMovedSlot,setTileVolume,setPatrolVolume,followRaid,tileAudio,channelAudio,slots,savedSlots,beforeRaid,manual,positions,groups,seconds,changedAt,index,current,running,
    paused,remaining,groupMuted,tiles,saved,setVolume,resize,reorderSlots,snapshot,hydrate,load,start,pause,show,stop}
}
