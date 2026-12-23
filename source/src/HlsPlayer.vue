<script setup lang="ts">
import { t } from './i18n'
import { wallWatchdog } from './wallWatchdog'
import type { TileAudio } from './wall'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { playbackState } from './playing'
import { enqueue, qualityCap, streams, zoomed } from './playback'
import { surfaceStatus } from './pluginSurface'
import { Play } from 'pulsoicon-vue/icons/play'
import { Pause } from 'pulsoicon-vue/icons/pause'
import { Volume2 } from 'pulsoicon-vue/icons/volume-2'
import { VolumeX } from 'pulsoicon-vue/icons/volume-x'
import { Expand } from 'pulsoicon-vue/icons/expand'
import { Shrink } from 'pulsoicon-vue/icons/shrink'
import QualityMenu from './QualityMenu.vue'
import Hls, { type ErrorData } from 'hls.js'
import { masterMuted, masterVolume, switchingWall, playbackPath, playerPreferences } from './player'

const props = defineProps<{ slotNumber:number; focused:boolean; zoomLabel:string; startPaused:boolean; patrol:boolean; background:boolean; silence:boolean; focusMute?:boolean; audio: TileAudio; login: string; zoom: boolean }>()
const emit = defineEmits<{ zoom: []; toggleFocusAudio: []; suspend: [paused: boolean] }>()
type Status = 'queued' | 'paused' | 'loading' | 'playing' | 'offline' | 'error'
const mediaKey = ref(0)
const video = ref<HTMLVideoElement>()
const status = ref<Status>('loading')
const paused = ref(props.startPaused)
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
interface Source { player: string; platform: string; qualities: number; segments: number; sequence: number | null; status: number; filter?: string[] }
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
    lines.push(t('Playlist HTTP {a} · sequence {b} · segments {c} · qualities {d}', { a: source.status || '—', b: source.sequence ?? '—', c: source.segments, d: source.qualities }))
  } else lines.push(t('Source —'))
  const current = hls?.levels[hls.currentLevel]
  const picked = current ? `${current.name || `${current.height}p`} ${current.width}x${current.height} ${megabits(current.bitrate)}` : '—'
  lines.push(t('Quality {a} ({b}) · slot {c}x{d} @{e}x · cap {f}p', { a: picked, b: hls?.autoLevelEnabled ? t('auto') : t('manual'), c: element.clientWidth, d: element.clientHeight, e: devicePixelRatio, f: hls?.levels[hls.autoLevelCapping]?.height ?? "—" }))
  const ranges = element.buffered
  const ahead = ranges.length ? ranges.end(ranges.length - 1) - element.currentTime : null
  lines.push(t('Buffer {a} · latency {b} · bandwidth {c}', { a: seconds(ahead), b: seconds(hls?.latency), c: megabits(hls?.bandwidthEstimate) }))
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

function setPlaying(active: boolean) {
  if (video.value) playbackState(video.value, active ? props.login : undefined)
}

function stop() {
  sampling?.abort()
  sampling = undefined
  generation++
  running = false
  path = undefined
  setPlaying(false)
  clearTimeout(retry)
  retry = undefined
  release?.()
  release = undefined
  const previous = hls
  hls = undefined
  previous?.destroy()
  const element = video.value
  if (element && element.hasAttribute('src')) {
    element.removeAttribute('src')
    element.load()
  }
}

function fail(reason: string, data?: ErrorData) {
  if (!running) return
  const code = data?.response?.code ?? 0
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

async function play() {
  const element = video.value
  if (!element || !running || paused.value) return
  const token = generation
  element.muted = muted.value
  element.volume = outputVolume.value
  try {
    await element.play()
  } catch {
    if (token !== generation || paused.value) return
    element.muted = true
    silenced.value = true
    await element.play().catch(() => {})
  }
  if (token === generation && element.paused && !paused.value) fail('playBlocked')
}

function cap(initial = false) {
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
  const index = qualityCap(hls.levels, element.clientWidth, element.clientHeight, devicePixelRatio, count,
    !visible || performance.now() < stressedUntil, hls.autoLevelCapping)
  if (initial) hls.startLevel = count > 4 ? 0 : index
  if (index === hls.autoLevelCapping) return
  hls.autoLevelCapping = index
  window.casterAccount?.('playerqualityauto')
}

function resize() {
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
      liveMaxLatencyDuration: 18,
    })
    player.on(Hls.Events.MANIFEST_PARSED, () => {
      if (player !== hls) return
      applyQuality(true)
      player.startLoad()
      void play()
    })
    player.on(Hls.Events.LEVELS_UPDATED, () => {
      if (player === hls) applyQuality()
    })
    player.on(Hls.Events.ERROR, (_, data) => {
      if (!data.fatal || hls !== player) return
      fail(data.details, data)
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
  status.value = 'playing'
  lastTime = video.value.currentTime
  progress = wallWatchdog.now()
}

function waiting() {
  if (!running || paused.value) return
  setPlaying(false)
  status.value = 'loading'
  healthySince = 0
  if (!release && level.value < 0) {
    stressedUntil = performance.now() + 15000
    cap()
  }
}

function checkProgress() {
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
    case 'pause':
    case 'seeking': return setPlaying(false)
    case 'seeked': lastTime = element.currentTime; break
    case 'ended': return fail('ended')
    case 'error': if (!hls && element.error) fail('videoElement')
  }
}
function togglePlay() {
  const element = video.value
  if (paused.value) {
    paused.value = false
    if (!running || !element) return schedule()
    progress = wallWatchdog.now()
    if (hls && Number.isFinite(hls.liveSyncPosition)) element.currentTime = hls.liveSyncPosition!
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
  props.audio.volume = value
  if (value > 0) props.audio.previous = value
  props.audio.muted = value === 0
  silenced.value = false
}
function applyQuality(initial = false) {
  if (!hls || !hls.levels.length) return
  const variants = hls.levels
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
  hls.autoLevelCapping = -1
  if (initial || next < 0) hls.loadLevel = next
  else if (hls.manualLevel !== next) hls.nextLevel = next
  cap(initial)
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
function goLive() {
  if (video.value && hls && Number.isFinite(hls.liveSyncPosition)) video.value.currentTime = hls.liveSyncPosition!
}

onMounted(() => {
  streams.value++
  observer = new ResizeObserver(resize)
  observer.observe(video.value!.parentElement!)
  monitor = setInterval(checkProgress, 2000)
  reset()
})
watch([streams, zoomed, () => props.audio], resize)
onBeforeUnmount(() => {
  emit('suspend', paused.value)
  streams.value--
  observer.disconnect()
  clearTimeout(resizeTimer)
  clearInterval(monitor)
  clearInterval(ticker)
  stop()
})
watch(() => props.login, () => { silenced.value = false; stressedUntil = 0; paused.value = false; reset() })
watch([() => playerPreferences.value.debug, streams], ([enabled]) => {
  clearInterval(ticker)
  debug.value = []
  if (!enabled) return
  void sample()
  ticker = setInterval(sample, 1000 * Math.max(1, Math.ceil(streams.value / 8)))
}, { immediate: true })
watch(() => props.login, () => { source = undefined; failure = ''; restarts = -1 }, { flush: 'sync' })
</script>

<template>
  <div class="hls-player" :class="status">
    <video :key="mediaKey" ref="video" playsinline :aria-label="t('Stream · {a}', { a: login })"
      @playing="mediaEvent" @waiting="mediaEvent" @pause="mediaEvent" @seeking="mediaEvent"
      @seeked="mediaEvent" @ended="mediaEvent" @error="mediaEvent"></video>
    <p v-if="status !== 'playing' && !paused" class="player-status" role="status">
      <span v-if="status === 'offline' || status === 'error'">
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
      <button type="button" class="live-edge" :title="t('Jump to live')" @click="goLive">{{ t('LIVE') }}</button>
      <QualityMenu v-if="levels.length" :levels="levels" :level="level" :disabled="focused || patrol"
        :title="focused && level >= 0 ? t('Highest quality') : t('Quality')" @choose="setLevel"/>
      <button type="button" :disabled="!focused" :title="zoomLabel" :aria-label="zoomLabel" @click="$emit('zoom')"><Shrink v-if="zoom" :size="16"/><Expand v-else :size="16"/></button>
    </div>
  </div>
</template>
