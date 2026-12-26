<script setup lang="ts">
import { resizingPane } from './paneWidths'
import { t } from './i18n'
import { wallWatchdog } from './wallWatchdog'
import type { TileAudio } from './wall'
import { computed, inject, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { playbackState } from './playing'
import { checkQualityDensity, enqueue, largerQualitySlot, qualityBudgets, qualityCap, qualityGeometry, registerQualityPicture, streams, zoomed } from './playback'
import { surfaceStatus } from './pluginSurface'
import { Play } from 'pulsoicon-vue/icons/play'
import { Pause } from 'pulsoicon-vue/icons/pause'
import { Volume2 } from 'pulsoicon-vue/icons/volume-2'
import { VolumeX } from 'pulsoicon-vue/icons/volume-x'
import { Expand } from 'pulsoicon-vue/icons/expand'
import { ExternalLink } from 'pulsoicon-vue/icons/external-link'
import { RefreshCw } from 'pulsoicon-vue/icons/refresh-cw'
import { openChatLink } from './chatLinks'
import { Shrink } from 'pulsoicon-vue/icons/shrink'
import QualityMenu from './QualityMenu.vue'
import Hls, { FetchLoader, type ErrorData, type HlsConfig, type LoaderCallbacks, type LoaderConfiguration, type LoaderContext } from 'hls.js'
import { masterMuted, masterVolume, switchingWall, playbackPath, playerPreferences } from './player'
import { announcesBreak, createLivePace, CROWDED_FLOOR, dateAt, DWELL, finishedEnd, GRACE, lingerTarget, LINGER_LIMIT, lingerPool, listsAhead, liveTarget, loadStep, MAX_BEHIND, PACED_STREAMS, pauseAllowance, RESUME_BUFFER, SELECTED_FLOOR, SETTLE, strained, UNSELECTED_FLOOR } from './livePace'

const props = defineProps<{ slotNumber:number; focused:boolean; zoomLabel:string; zoomTitle:string; zoomKeys?:string; startPaused:boolean; patrol:boolean; background:boolean; silence:boolean; focusMute?:boolean; audio: TileAudio; login: string; zoom: boolean }>()
const emit = defineEmits<{ zoom: []; toggleFocusAudio: [restore?: boolean]; volume: [number]; failed: [boolean]; suspend: [paused: boolean] }>()
type Status = 'queued' | 'paused' | 'loading' | 'playing' | 'offline' | 'error' | 'subscriberOnly'
const mediaKey = ref(0)
const video = ref<HTMLVideoElement>()
const status = ref<Status>('loading')
watch(status, state => {
  if (state === 'playing') emit('failed',false)
  else if (['offline','error','subscriberOnly'].includes(state)) emit('failed',true)
})
const paused = ref(props.startPaused)
let settledBudget: number | undefined
let lastLevels: Hls['levels'] = []
let lastCap = -1
const largerSlot = inject(largerQualitySlot, ref<number>())
let unregisterQuality: (() => void) | undefined

function countStream(active: boolean) {
  if (active && !unregisterQuality) {
    streams.value++
    unregisterQuality = registerQualityPicture(readPicture)
  } else if (!active && unregisterQuality) {
    streams.value--
    unregisterQuality()
    unregisterQuality = undefined
  }
}

function readPicture() {
  const element = video.value
  if (!element || props.background) return
  return { levels: lastLevels, width: element.clientWidth, height: element.clientHeight, density: devicePixelRatio,
    previous: lastCap, larger: props.slotNumber === largerSlot.value }
}
const silenced = ref(false)
const muted = computed(() => switchingWall.value || props.background || props.silence || masterMuted.value || (props.focusMute ?? props.audio.muted) || silenced.value || props.audio.volume === 0)
const outputVolume = computed(() => props.audio.volume * (masterVolume.value / 100))
const percentage = computed(() => Math.round(props.audio.volume * 100) + '%')
watch(() => props.audio, () => { silenced.value = false })
watch(muted, value => {
  if (value && video.value) video.value.muted = true
}, { flush: 'sync' })
watch([video, muted, outputVolume], () => {
  if (!video.value) return
  video.value.volume = outputVolume.value
  video.value.muted = muted.value
}, { flush: 'post' })
const levels = ref<{ index: number; name: string }[]>([])
const level = ref(-1)
let hls: Hls | undefined
let retry: ReturnType<typeof setTimeout> | undefined
interface Source { player: string; platform: string; qualities: number; segments: number; ahead?: number; clock?: number | null; sequence: number | null; status: number; filter?: string[] }
const debug = ref<string[]>([])
let ticker: ReturnType<typeof setInterval> | undefined
let source: Source | undefined
let sampling: AbortController | undefined
let restarts = -1
let failure = ''

function megabits(value: number | undefined) {
  return value && Number.isFinite(value) ? `${(value / 1e6).toFixed(1)}Mbps` : '—'
}
function seconds(value: number | null | undefined) {
  return value != null && Number.isFinite(value) ? `${value.toFixed(1)}s` : '—'
}
function render() {
  const element = video.value
  if (!element) return
  const lines = []
  if (source) {
    lines.push(t('Source {a}/{b}', { a: source.player, b: source.platform }))
    if (Array.isArray(source.filter)) lines.push(...source.filter.filter(line => typeof line === 'string'))
    lines.push(t('Playlist HTTP {a} · sequence {b} · segments {c} · qualities {d}', { a: source.status || '—', b: source.sequence ?? '—', c: source.ahead ? `${source.segments}+${source.ahead}` : source.segments, d: source.qualities }))
  } else lines.push(t('Source —'))
  const current = hls?.levels[hls.currentLevel]
  const picked = current ? `${current.name || `${current.height}p`} ${current.width}x${current.height} ${megabits(current.bitrate)}` : '—'
  lines.push(t('Quality {a} ({b}) · slot {c}x{d} @{e}x · cap {f}p', { a: picked, b: hls?.autoLevelEnabled ? t('auto') : t('manual'), c: element.clientWidth, d: element.clientHeight, e: devicePixelRatio, f: hls?.levels[hls.autoLevelCapping]?.height ?? "—" }))
  const ranges = element.buffered
  const ahead = ranges.length ? ranges.end(ranges.length - 1) - element.currentTime : null
  const date = hls ? dateAt(hls.latestLevelDetails?.fragments, element.currentTime) ?? hls.playingDate?.getTime() : null
  const behind = typeof date === 'number' && typeof source?.clock === 'number' ? (Date.now() + source.clock - date) / 1000 : null
  lines.push(t('Buffer {a} · behind live {b} · bandwidth {c}', { a: seconds(ahead), b: seconds(behind), c: megabits(hls?.bandwidthEstimate) }))
  if (hls) lines.push(t('Buffer floor {a} · speed {b} · low latency {c}', { a: paced() && !onBreak() ? seconds(pace.floor(tip ? SELECTED_FLOOR : UNSELECTED_FLOOR)) : '—', b: `${element.playbackRate.toFixed(2)}x`, c: tip && !onBreak() ? t('on') : t('off') }))
  const quality = element.getVideoPlaybackQuality?.()
  lines.push(t('Dropped frames {a} · restarts {b} · state {c}', { a: quality ? `${quality.droppedVideoFrames}/${quality.totalVideoFrames}` : '—', b: Math.max(restarts, 0), c: status.value }))
  lines.push(...surfaceStatus(props.login))
  if (failure) lines.push(t('Last error {a}', { a: failure }))
  debug.value = lines
}
async function sample() {
  render()
  if (sampling || !running || !path) return
  const controller = new AbortController()
  sampling = controller
  try {
    const response = await fetch(`${path}debug.json`, { signal: controller.signal })
    const next = response.ok ? await response.json() as Source : undefined
    if (controller.signal.aborted) return
    source = next
  } catch {
    if (controller.signal.aborted) return
    source = undefined
  }
  sampling = undefined
  if (playerPreferences.value.debug) render()
}

let release: (() => void) | undefined
let attempts = 0
let started = 0
let progress = 0
let lastTime = 0
let healthySince = 0
let stressedUntil = 0
let frames = 0
let dropped = 0
const manual = defineModel<string>('manual', { required: true })
let generation = 0
let monitor: ReturnType<typeof setInterval>
let resizeTimer: ReturnType<typeof setTimeout> | undefined
let observer: ResizeObserver
let running = false
let path: string | undefined
const pace = createLivePace()
const streaming = typeof ReadableStream === 'function' && typeof Request === 'function' && typeof AbortController === 'function'
let mode: 'plain' | 'low' | 'linger' = 'plain'
let tip = false
let moved = false
let focusedAt = performance.now()
let lingerSince = 0
let settling = 0
let estimate = NaN
let excused = -Infinity
let cutUntil = -Infinity
let held: ReturnType<typeof setInterval> | undefined
let lowBlockedUntil = 0

function paced() {
  return streams.value <= PACED_STREAMS
}
function lowAllowed() {
  return streaming && paced() && !props.patrol && !props.background && performance.now() >= lowBlockedUntil
}
function onBreak() {
  return announcesBreak(hls?.latestLevelDetails?.dateRanges)
}
function low() {
  return mode !== 'plain'
}
function speed(rate: number) {
  const element = video.value
  if (element && !held && element.playbackRate !== rate) element.playbackRate = rate
}
function resume() {
  if (!held) return
  clearInterval(held)
  held = undefined
  cutUntil = -Infinity
  excused = Math.min(excused, performance.now() + 500)
  pace.reset()
  speed(1)
}
function hold() {
  const element = video.value
  if (!element || held) return
  const until = cutUntil
  let arrived = 0
  element.playbackRate = 0
  held = setInterval(() => {
    const now = performance.now()
    const ranges = element.buffered
    const ahead = ranges.length ? ranges.end(ranges.length - 1) - element.currentTime : 0
    if (!arrived && ahead >= 0.5) arrived = now
    if (now >= until || (arrived && now - arrived >= RESUME_BUFFER * 1000)) resume()
  }, 100)
}
function cut() {
  cutUntil = excused = performance.now() + pauseAllowance(hls?.latestLevelDetails?.averagetargetduration)
}
function evict() {
  leaveLow(false)
}
function enterLow() {
  if (mode === 'plain' && hls) estimate = hls.bandwidthEstimate
  if (mode === 'linger') lingerPool.leave(evict)
  if (hls) {
    hls.config.progressive = true
    hls.config.liveMaxLatencyDuration = Infinity
  }
  mode = 'low'
  pace.restart()
}
function leaveLow(prepared: boolean) {
  if (mode === 'plain') return
  if (mode === 'linger') lingerPool.leave(evict)
  mode = 'plain'
  pace.restart()
  if (tip && !prepared && running && !paused.value) cut()
  tip = false
  if (!hls) return
  hls.config.liveMaxLatencyDuration = MAX_BEHIND
  if (Number.isFinite(estimate)) hls.bandwidthEstimate = estimate
  applyQuality()
}
function pin() {
  if (!hls || level.value >= 0) return
  const index = hls.autoLevelCapping
  if (index >= 0 && hls.loadLevel !== index) hls.loadLevel = index
}
function linger() {
  if (!tip) return leaveLow(true)
  mode = 'linger'
  lingerSince = performance.now()
  lingerPool.join(evict)
  applyQuality()
}
watch(() => props.focused, focused => {
  focusedAt = performance.now()
  if (focused && mode === 'linger') enterLow()
  else if (focused && mode === 'low') pace.restart()
}, { flush: 'sync' })

function setPlaying(active: boolean) {
  if (video.value) playbackState(video.value, active ? props.login : undefined)
}

function stop() {
  nativeFailure?.abort()
  nativeFailure = undefined
  sampling?.abort()
  sampling = undefined
  generation++
  running = false
  path = undefined
  resume()
  if (mode === 'linger') lingerPool.leave(evict)
  mode = 'plain'
  tip = false
  cutUntil = -Infinity
  setPlaying(false)
  clearTimeout(retry)
  retry = undefined
  release?.()
  release = undefined
  const previous = hls
  hls = undefined
  settledBudget = undefined
  previous?.destroy()
  const element = video.value
  if (element && element.hasAttribute('src')) {
    element.removeAttribute('src')
    element.load()
  }
}

function fail(reason: string, data?: ErrorData, code = data?.response?.code ?? 0) {
  if (!running) return
  const subscriberOnly = reason === 'subscriberOnly'
  const offline = code === 404
  failure = code ? `${reason} HTTP ${code}` : reason
  if (!paused.value) {
    window.casterPlaybackFailure?.({
      slot: props.slotNumber,
      reason,
      errorType: data?.type ?? 'local',
      fatal: data?.fatal ?? false,
      httpClass: code >= 100 && code <= 599 ? Math.floor(code / 100) : 0,
      retry: attempts,
      quality: reason === 'unsupported' ? 'unavailable' : !hls ? 'native' : props.focused && level.value >= 0 ? 'focused' : level.value >= 0 ? 'manual' : 'auto',
    })
  }
  stop()
  if (paused.value) {
    status.value = 'paused'
    return
  }
  if (subscriberOnly) {
    status.value = 'subscriberOnly'
    countStream(false)
    attempts = 0
    retry = setTimeout(retryNow, 300000)
    return
  }
  countStream(true)
  status.value = offline ? 'offline' : 'error'
  const delay = Math.min(60000, (offline ? 30000 : 3000) * 2 ** attempts)
  attempts = Math.min(attempts + 1, 5)
  retry = setTimeout(retryNow, delay)
}

function retryNow() {
  if (retry !== undefined) schedule()
}

function schedule() {
  stop()
  if (paused.value) {
    status.value = 'paused'
    return
  }
  status.value = 'queued'
  const token = generation
  if (generation > 1) mediaKey.value++
  void nextTick(() => {
    if (token === generation) release = enqueue(start)
  })
}

function reset() {
  attempts = 0
  schedule()
}

let nativeFailure: AbortController | undefined

async function failNative(reason: string) {
  if (!running || !path || nativeFailure) return
  const controller = nativeFailure = new AbortController()
  const token = generation
  let restricted = false
  try {
    const response = await fetch(`${path}debug.json`, { signal: controller.signal })
    restricted = response.ok && (await response.json()).status === 403
  } catch {}
  if (token === generation) fail(restricted ? 'subscriberOnly' : reason, undefined, restricted ? 403 : 0)
  if (nativeFailure === controller) nativeFailure = undefined
}

async function play() {
  const element = video.value
  if (!element || !running || paused.value) return
  const token = generation
  element.muted = muted.value
  element.volume = outputVolume.value
  try {
    await element.play()
  } catch {
    if (token !== generation || paused.value || nativeFailure) return
    element.muted = true
    silenced.value = true
    await element.play().catch(() => {})
  }
  if (token !== generation || !element.paused || paused.value) return
  if (hls) fail('playBlocked')
  else void failNative('playBlocked')
}

function cap(initial = false) {
  if (resizingPane.value && !initial) return
  const element = video.value
  if (!element || !hls?.levels.length || level.value !== -1) return
  if (props.background) {
    hls.autoLevelCapping = 0
    if (initial) hls.startLevel = 0
    return
  }
  const full = zoomed.value
  const visible = !full || full.contains(element)
  const count = full ? 1 : streams.value
  if (!resizeTimer) settledBudget = !full && largerSlot.value && count > 4
    ? qualityBudgets.value?.get(readPicture) : undefined
  const index = qualityCap(hls.levels, element.clientWidth, element.clientHeight, devicePixelRatio, count,
    !visible || performance.now() < stressedUntil, hls.autoLevelCapping, count > 4 ? settledBudget : undefined)
  if (initial) hls.startLevel = count > 4 ? 0 : index
  lastCap = index
  if (index === hls.autoLevelCapping) return
  hls.autoLevelCapping = index
  window.casterAccount?.('playerqualityauto')
}

function resize() {
  if (resizingPane.value) return
  clearTimeout(resizeTimer)
  resizeTimer = setTimeout(() => { resizeTimer = undefined; cap() }, 700)
}

function start() {
  const element = video.value
  if (!element) return release?.()
  running = true
  restarts++
  started = progress = wallWatchdog.now()
  healthySince = lastTime = frames = dropped = 0
  pace.reset()
  pace.forgive()
  moved = false
  settling = 0
  estimate = NaN
  status.value = 'loading'
  levels.value = []
  level.value = -1
  window.casterAccount?.('playerstarted')
  path = playbackPath(props.login)
  const url = `${path}master.m3u8`
  if (Hls.isSupported()) {
    const player = hls = new Hls({
      autoStartLoad: false,
      enableWorker: streams.value <= 8,
      maxBufferLength: 8,
      maxMaxBufferLength: 12,
      backBufferLength: 3,
      liveSyncDuration: 6,
      liveMaxLatencyDuration: MAX_BEHIND,
      progressive: streaming,
      fLoader: class extends FetchLoader {
        load(context: LoaderContext, config: LoaderConfiguration, callbacks: LoaderCallbacks<LoaderContext>) {
          const bitrate = 'frag' in context ? hls?.levels[(context as { frag: { level: number } }).frag.level]?.bitrate : undefined
          super.load(context, { ...config, highWaterMark: loadStep(config.highWaterMark, bitrate) }, callbacks)
        }
      } as HlsConfig['fLoader'],
      fetchSetup: (context, init) => new Request('type' in context && context.type === 'level' && low() ? `${context.url}?low` : context.url, init),
    })
    player.on(Hls.Events.MANIFEST_PARSED, () => {
      if (player !== hls) return
      countStream(true)
      applyQuality(true)
      player.startLoad()
      void play()
    })
    player.config.progressive = false
    player.on(Hls.Events.LEVELS_UPDATED, () => {
      if (player !== hls) return
      if (largerSlot.value) qualityGeometry.value++
      applyQuality()
    })
    player.on(Hls.Events.FRAG_LOADED, () => {
      if (player === hls) player.config.progressive = mode !== 'plain'
    })
    player.on(Hls.Events.ERROR, (_, data) => {
      if (hls !== player) return
      if (data.details === Hls.ErrorDetails.FRAG_LOAD_ERROR || data.details === Hls.ErrorDetails.FRAG_LOAD_TIMEOUT) lowBlockedUntil = performance.now() + 60000
      const playlistError = data.details === Hls.ErrorDetails.MANIFEST_LOAD_ERROR || data.details === Hls.ErrorDetails.LEVEL_LOAD_ERROR
      if (playlistError && data.response?.code === 403) fail('subscriberOnly', data)
      else if (data.fatal) fail(data.details, data)
    })
    player.loadSource(url)
    player.attachMedia(element)
  } else if (element.canPlayType('application/vnd.apple.mpegurl')) {
    element.src = url
    void play()
  } else fail('unsupported')
}

function playing() {
  if (!running || paused.value || !video.value || video.value.paused) return
  release?.()
  release = undefined
  paused.value = false
  countStream(true)
  status.value = 'playing'
  pace.recovered(performance.now())
  lastTime = video.value.currentTime
  progress = wallWatchdog.now()
}

function keepPace() {
  const element = video.value
  if (!hls || !element || paused.value || status.value !== 'playing' || element.seeking || held) return
  const ranges = element.buffered
  if (!ranges.length) return
  const now = performance.now()
  const details = hls.latestLevelDetails
  const period = details?.averagetargetduration
  const ahead = ranges.end(ranges.length - 1) - element.currentTime
  if (mode === 'plain' && props.focused && lowAllowed() && now - focusedAt >= DWELL) enterLow()
  else if (mode !== 'plain' && !lowAllowed()) leaveLow(false)
  else if (mode === 'low' && !props.focused && now - focusedAt >= GRACE) linger()
  const listed = mode !== 'plain' && listsAhead(details?.fragments)
  if (tip && !listed) cut()
  if (listed && !tip) settling = now + SETTLE
  tip = listed
  if (!paced()) {
    if (!moved) return speed(1)
    const { rate, ready } = pace.build(now, ahead, CROWDED_FLOOR, period)
    if (ready) {
      moved = false
      pace.reset()
    }
    return speed(ready ? 1 : rate)
  }
  if (announcesBreak(details?.dateRanges)) {
    if (mode === 'linger') leaveLow(true)
    pace.reset()
    return speed(1)
  }
  if (mode === 'linger') {
    if (!listed) leaveLow(true)
    else {
      pin()
      const { rate, ready } = pace.build(now, ahead, lingerTarget(period, pace.floor(UNSELECTED_FLOOR)), period)
      if (!ready && now - lingerSince < LINGER_LIMIT) return speed(rate)
      leaveLow(ready)
    }
  }
  if (now < settling) return pace.restart()
  if (mode === 'low' && !props.focused) return
  const { rate, skip } = pace.sample(now, ahead, tip ? SELECTED_FLOOR : UNSELECTED_FLOOR, period, !tip)
  if (skip) {
    excused = Math.max(excused, now + 1500)
    element.currentTime += skip
  }
  if (skip || rate !== 1) moved = true
  speed(rate)
}

function waiting() {
  if (!running || paused.value) return
  const now = performance.now()
  if (now < cutUntil) return hold()
  if (now < excused) return
  if (status.value === 'playing' && !video.value?.seeking) pace.stalled(now)
  setPlaying(false)
  status.value = 'loading'
  healthySince = 0
  if (!release && level.value < 0 && mode === 'plain' &&
      (!paced() || strained(hls?.bandwidthEstimate, hls?.levels[hls.loadLevel]?.bitrate))) {
    stressedUntil = now + 15000
    cap()
  }
}

function checkProgress() {
  checkQualityDensity(devicePixelRatio)
  const element = video.value
  if (!running || !element || paused.value) return
  const now = performance.now()
  if (release && wallWatchdog.expired(started)) return fail('startupTimeout')
  if (element.currentTime > lastTime && !element.paused && !element.ended && !element.seeking &&
      element.readyState >= 3 && status.value === 'playing') {
    progress = wallWatchdog.now()
    setPlaying(true)
    if (!healthySince) healthySince = now
    if (now - healthySince >= 30000) attempts = 0
  } else if (wallWatchdog.expired(progress)) return fail('stalled')
  else {
    healthySince = 0
    setPlaying(false)
  }
  lastTime = element.currentTime
  const quality = element.getVideoPlaybackQuality?.()
  if (quality) {
    const delta = quality.totalVideoFrames - frames
    if (delta >= 10 && quality.droppedVideoFrames - dropped > delta * 0.1) stressedUntil = now + 15000
    frames = quality.totalVideoFrames
    dropped = quality.droppedVideoFrames
  }
  if (!resizeTimer) cap()
}

function mediaEvent(event: Event) {
  const element = video.value
  if (!running || !element || event.target !== element) return
  switch (event.type) {
    case 'playing': return playing()
    case 'waiting': return waiting()
    case 'timeupdate': return keepPace()
    case 'seeking': if (performance.now() < excused) break
    case 'pause': pace.reset(); return setPlaying(false)
    case 'seeked': lastTime = element.currentTime; break
    case 'ended': return fail('ended')
    case 'error': if (!hls && element.error) void failNative('videoElement')
  }
}
function togglePlay() {
  const element = video.value
  if (paused.value) {
    paused.value = false
    if (!running || !element) return schedule()
    progress = wallWatchdog.now()
    pace.reset()
    toLive()
    void play()
  } else {
    paused.value = true
    healthySince = 0
    if (!running || release || !element) {
      stop()
      status.value = 'paused'
      return
    }
    generation++
    setPlaying(false)
    resume()
    element.playbackRate = 1
    element.pause()
  }
}
let manualPlayback: {paused:boolean; silenced:boolean} | undefined
watch(() => props.patrol, active => {
  if (active) {
    manualPlayback = {paused:paused.value, silenced:silenced.value}
  } else if (manualPlayback) {
    silenced.value = manualPlayback.silenced
    if (paused.value !== manualPlayback.paused) togglePlay()
    manualPlayback = undefined
  }
})
function toggleMute() {
  if (masterMuted.value || props.silence) return
  if (props.focusMute !== undefined) {
    if (props.patrol) {
      const restore = !props.audio.volume || silenced.value
      if (!props.audio.volume) emit('volume', props.audio.previous)
      emit('toggleFocusAudio', restore)
      silenced.value = false
      return
    }
    const wasZero = props.audio.volume === 0
    if (wasZero) props.audio.volume = props.audio.previous
    if (wasZero || props.focusMute || silenced.value) props.audio.muted = false
    if (props.focusMute || (!wasZero && !silenced.value)) emit('toggleFocusAudio')
    silenced.value = false
    return
  }
  props.audio.muted = !muted.value
  if (!props.audio.volume) props.audio.volume = props.audio.previous
  silenced.value = false
}
function setVolume(event: Event) {
  const value = (event.target as HTMLInputElement).valueAsNumber
  if (props.patrol) {
    if (props.focusMute === undefined) props.audio.muted = value === 0
    emit('volume', value)
    silenced.value = false
    return
  }
  props.audio.volume = value
  if (value > 0) props.audio.previous = value
  props.audio.muted = value === 0
  silenced.value = false
}
function applyQuality(initial = false) {
  if (!hls || !hls.levels.length) return
  const variants = lastLevels = hls.levels
  if (initial && largerSlot.value) qualityGeometry.value++
  levels.value = variants.map((entry, index) => ({ index, name: entry.name || `${entry.height}p` }))
  let next = -1
  if (props.focused) {
    next = variants.map(({width, height, bitrate, frameRate}, index) => ({index, pixels:width * height, bitrate, frameRate}))
      .filter(v => v.pixels > 0)
      .sort((a,b) => b.pixels - a.pixels || b.frameRate - a.frameRate || b.bitrate - a.bitrate)[0]?.index ?? -1
  } else if (!props.background && !props.patrol) {
    next = levels.value.findIndex(entry => entry.name === manual.value)
  }
  level.value = next
  if (mode === 'low' && !props.focused && !initial) return
  hls.autoLevelCapping = -1
  if (initial || next < 0) hls.loadLevel = next
  else if (hls.manualLevel !== next) {
    excused = Math.max(excused, performance.now() + 3000)
    hls.nextLevel = next
  }
  cap(initial)
  if (mode === 'linger') pin()
}
watch([manual, () => props.background, () => props.focused, () => props.patrol], () => {
  applyQuality()
}, {flush:'post'})
function setLevel(index: number) {
  if (!hls || props.focused || props.patrol) return
  window.casterAccount?.(index < 0 ? 'playerqualityauto' : 'playerqualitymanual')
  level.value = index
  manual.value = levels.value[level.value]?.name ?? ''
  if (level.value < 0) {
    hls.loadLevel = -1
    cap()
  } else {
    hls.autoLevelCapping = -1
    hls.currentLevel = level.value
  }
}
function toLive() {
  const element = video.value
  if (!element || !hls || held) return
  const now = performance.now()
  const ranges = element.buffered
  const ahead = ranges.length ? ranges.end(ranges.length - 1) - element.currentTime : 0
  const period = hls.latestLevelDetails?.averagetargetduration ?? 2
  const base = tip ? SELECTED_FLOOR : UNSELECTED_FLOOR
  const spare = paced() && !onBreak() ? pace.surplus(now, base, period) ?? ahead - pace.floor(base) - period : 0
  const target = liveTarget(element.currentTime, spare, hls.liveSyncPosition,
    tip ? finishedEnd(hls.latestLevelDetails?.fragments) : undefined, pace.floor(base))
  if (target === undefined) return
  excused = Math.max(excused, now + 1500)
  pace.restart()
  element.currentTime = target
}

onMounted(() => {
  countStream(true)
  observer = new ResizeObserver(() => {
    if (resizingPane.value) return
    if (largerSlot.value && !zoomed.value) qualityGeometry.value++
    else resize()
  })
  observer.observe(video.value!.parentElement!)
  monitor = setInterval(checkProgress, 2000)
  reset()
})
watch([streams, zoomed, largerSlot, () => props.audio], resize)
watch(resizingPane, active => { if (!active) resize() })
watch(qualityGeometry, () => {
  if (largerSlot.value && !zoomed.value) resize()
}, { flush: 'post' })
watch(() => props.background, () => {
  if (largerSlot.value) qualityGeometry.value++
})
onBeforeUnmount(() => {
  emit('suspend', paused.value)
  countStream(false)
  observer.disconnect()
  clearTimeout(resizeTimer)
  clearInterval(monitor)
  clearInterval(ticker)
  stop()
})
watch(() => props.login, () => { lastLevels = []; lastCap = -1; countStream(true); qualityGeometry.value++; silenced.value = false; stressedUntil = 0; paused.value = false; reset() })
watch([() => playerPreferences.value.debug, streams], ([enabled]) => {
  clearInterval(ticker)
  debug.value = []
  if (!enabled) return
  void sample()
  ticker = setInterval(sample, 1000 * Math.max(1, Math.ceil(streams.value / 8)))
}, { immediate: true })
watch(() => props.login, () => { source = undefined; failure = ''; restarts = -1; lowBlockedUntil = 0; pace.clear() }, { flush: 'sync' })
</script>

<template>
  <div class="hls-player" :class="status">
    <video :key="mediaKey" ref="video" playsinline :aria-label="t('Stream · {a}', { a: login })"
      @playing="mediaEvent" @waiting="mediaEvent" @pause="mediaEvent" @seeking="mediaEvent" @timeupdate="mediaEvent"
      @seeked="mediaEvent" @ended="mediaEvent" @error="mediaEvent"></video>
    <p v-if="status !== 'playing' && !paused" class="player-status" role="status">
      <span v-if="status === 'subscriberOnly'" class="subscriber-status">
        <span class="subscriber-label">{{ t('Subscribers only') }}</span>
        <span class="subscriber-actions">
          <button type="button" :aria-label="t('Open channel on Twitch')" :title="t('Open channel on Twitch')" @click="openChatLink($event, login, 'https://www.twitch.tv/' + login)"><ExternalLink :size="14" aria-hidden="true"/></button>
          <button type="button" :aria-label="t('Retry now')" :title="t('Retry now')" @click="retryNow"><RefreshCw :size="14" aria-hidden="true"/></button>
        </span>
      </span>
      <span v-else-if="status === 'offline' || status === 'error'">
        {{ t('{a}. Retrying automatically', { a: status === 'offline' ? t('Channel offline') : t('Playback failed') }) }}
        <button type="button" @click="retryNow">{{ t('Retry now') }}</button>
      </span>
      <span v-else>{{ status === 'queued' ? t('Waiting to start…') : t('Loading…') }}</span>
    </p>
    <pre v-if="debug.length" class="player-debug" aria-hidden="true">{{ debug.join('\n') }}</pre>
    <button v-if="silenced && !masterMuted && !silence" type="button" class="player-unmute" @click="toggleMute">{{ t('Unmute') }}</button>
    <div v-if="status === 'playing' || paused" class="player-controls">
      <button type="button" :aria-label="paused ? t('Play') : t('Pause')" :title="paused ? t('Play') : t('Pause')" @click="togglePlay"><Play v-if="paused" :size="16"/><Pause v-else :size="16"/></button>
      <button type="button" :aria-label="muted ? t('Unmute') : t('Mute')" :title="muted ? t('Unmute') : t('Mute')" :aria-pressed="muted" :disabled="masterMuted || silence" @click="toggleMute"><VolumeX v-if="muted" :size="16"/><Volume2 v-else :size="16"/></button>
      <label class="volume-control">
        <input type="range" min="0" max="1" step="0.01" :value="audio.volume" :aria-valuetext="percentage" :aria-label="t('Volume')" @input="setVolume">
        <output>{{ percentage }}</output>
      </label>
      <button type="button" class="live-edge" :title="t('Jump to live')" @click="toLive">{{ t('LIVE') }}</button>
      <QualityMenu v-if="levels.length" :levels="levels" :level="level" :disabled="focused || patrol"
        :title="focused && level >= 0 ? t('Highest quality') : t('Quality')" @choose="setLevel"/>
      <button type="button" :disabled="!focused" :title="zoomTitle" :aria-keyshortcuts="zoomKeys" :aria-label="zoomLabel" @click="$emit('zoom')"><Shrink v-if="zoom" :size="16"/><Expand v-else :size="16"/></button>
    </div>
  </div>
</template>
