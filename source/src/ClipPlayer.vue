<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Maximize } from 'pulsoicon-vue/icons/maximize'
import { Minimize } from 'pulsoicon-vue/icons/minimize'
import { Pause } from 'pulsoicon-vue/icons/pause'
import { Play } from 'pulsoicon-vue/icons/play'
import { RotateCcw } from 'pulsoicon-vue/icons/rotate-ccw'
import { Volume2 } from 'pulsoicon-vue/icons/volume-2'
import { VolumeX } from 'pulsoicon-vue/icons/volume-x'
import LargerSlotIcon from './LargerSlotIcon.vue'
import { t } from './i18n'
import { qualityCap, registerQualityPicture, streams } from './playback'
import { masterVolume } from './player'

const props = defineProps<{
  slug: string; duration?: number | null; mutedByWall: boolean; mutedBySelection: boolean; initialVolume: number
  canEnlargePartially?: boolean; larger?: boolean; zoom: boolean; focused: boolean; zoomLabel: string; zoomTitle: string; zoomKeys?: string
}>()
const emit = defineEmits<{ close: []; zoom: []; toggleLarger: []; unmute: [] }>()
const video = ref<HTMLVideoElement>()
const picture = ref<HTMLElement>()
const state = ref<'loading' | 'ready' | 'failed' | 'missing'>('loading')
const paused = ref(true)
const duration = ref(props.duration ?? 0)
const elapsed = ref(0)
const muted = ref(false)
const autoplayMuted = ref(false)
const volume = ref(props.initialVolume || 1)
let lastVolume = volume.value
const remaining = ref(0)
const dragging = ref(false)
const silent = computed(() => muted.value || props.mutedByWall || props.mutedBySelection || volume.value === 0)
const base = `${window.casterPlayer?.base ?? '/play/'}clip/${props.slug}/`
const controller = new AbortController()
let file: string | undefined
let source: 'h264' | 'hevc' | undefined
let alternate: 'h264' | 'hevc' | undefined
let hasAlternate = false
let missingPicture: {at: number; position: number} | undefined
let unregisterQuality: (() => void) | undefined
let reloaded = false
let switched = false
let retryTimer: ReturnType<typeof setTimeout> | undefined
let stallTimer: ReturnType<typeof setTimeout> | undefined
let countdownTimer: ReturnType<typeof setTimeout> | undefined
let deadline = 0
let scrubbing: number | undefined
let attempt = 0
let wantsPlayback = true
let resumeAt = 0

function time(value: number) {
  const seconds = Math.max(0, Math.floor(value))
  return Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0')
}

function stopCountdown() {
  clearTimeout(countdownTimer)
  deadline = 0
  remaining.value = 0
}

function updateCountdown() {
  clearTimeout(countdownTimer)
  if (!deadline || dragging.value || state.value !== 'ready') return
  const left = deadline - Date.now()
  if (left <= 0) {
    stopCountdown()
    emit('close')
  } else {
    remaining.value = Math.ceil(left / 1000)
    countdownTimer = setTimeout(updateCountdown, left - (remaining.value - 1) * 1000)
  }
}

function ended() {
  const element = video.value
  if (!wantsPlayback || !element?.ended || dragging.value || element.seeking || state.value !== 'ready') return
  if (!deadline) deadline = Date.now() + 10_000
  updateCountdown()
}

function applyAudio() {
  if (video.value) {
    video.value.volume = volume.value * masterVolume.value / 100
    video.value.muted = silent.value
  }
}
watch([silent, volume, masterVolume], applyAudio, {flush:'sync'})

async function play() {
  const element = video.value
  wantsPlayback = true
  const playingAttempt = attempt
  if (!element) return
  try {
    await element.play()
  } catch (error) {
    if (controller.signal.aborted || playingAttempt !== attempt || !(error instanceof DOMException) || error.name !== 'NotAllowedError') return
    muted.value = true
    autoplayMuted.value = true
    try { await element.play() } catch {}
  }
}

function unmute() {
  if (props.mutedBySelection) emit('unmute')
  muted.value = false
  autoplayMuted.value = false
  if (!volume.value) volume.value = lastVolume
}
function setVolume(event: Event) {
  const value = (event.target as HTMLInputElement).valueAsNumber
  volume.value = value
  if (value) {
    lastVolume = value
    unmute()
  }
}

function toggle() {
  const element = video.value
  if (!element) return
  if (!element.paused) {
    wantsPlayback = false
    element.pause()
  }
  else {
    if (deadline || element.ended || (element.duration > 0 && element.currentTime >= element.duration)) {
      stopCountdown()
      element.currentTime = 0
    }
    void play()
  }
}

async function open() {
  const opening = ++attempt
  stopCountdown()
  state.value = 'loading'
  await nextTick()
  const element = video.value
  if (!element || !picture.value || controller.signal.aborted) return
  try {
    if (file === undefined) {
      const response = await fetch(base + (alternate ? `qualities-${alternate}` : 'qualities'), {signal:controller.signal})
      if (controller.signal.aborted || opening !== attempt) return
      if (response.status === 404) {
        state.value = 'missing'
        return
      }
      if (!response.ok) throw new Error()
      const qualities: {source: 'h264' | 'hevc'; heights: number[]; portrait: boolean; alternate: boolean} = await response.json()
      const {heights} = qualities
      if (controller.signal.aborted || opening !== attempt) return
      const levels = heights.map(height => ({height, width:Math.round(height * (qualities.portrait ? 9 / 16 : 16 / 9))}))
      const index = qualityCap(levels, picture.value.clientWidth, picture.value.clientHeight, devicePixelRatio, 1, false)
      if (heights[index] === undefined || !['h264','hevc'].includes(qualities.source)) throw new Error()
      hasAlternate = qualities.alternate
      source = qualities.source
      file = `${source}-${heights[index]}`
    }
    applyAudio()
    element.src = `${base}${file}.mp4`
  } catch {
    if (opening === attempt && !controller.signal.aborted) fail()
  }
}

function waiting() {
  const element = video.value
  if (!element || element.paused || !navigator.onLine || stallTimer !== undefined) return
  const position = element.currentTime
  stallTimer = setTimeout(() => {
    stallTimer = undefined
    if (element === video.value && !element.paused && !element.ended && !dragging.value &&
        navigator.onLine && element.readyState < HTMLMediaElement.HAVE_FUTURE_DATA) {
      if (element.currentTime === position) fail()
      else waiting()
    }
  }, 10000)
}

function checkBuffer() {
  if (video.value && video.value.readyState < HTMLMediaElement.HAVE_FUTURE_DATA) waiting()
}

function clearStall() {
  clearTimeout(stallTimer)
  stallTimer = undefined
}

function started() {
  wantsPlayback = true
  sync()
}

function mediaError() {
  const code = video.value?.error?.code
  fail(code === 3 || (code === 4 && reloaded))
}

function fail(decode = false) {
  if (controller.signal.aborted || retryTimer !== undefined || state.value === 'failed' || state.value === 'missing') return
  clearStall()
  if (state.value === 'ready') resumeAt = video.value?.currentTime || elapsed.value
  stopCountdown()
  state.value = 'loading'
  video.value?.pause()
  if (decode) {
    if (switched || !hasAlternate || !source) {
      state.value = 'failed'
      return
    }
    switched = true
    alternate = source === 'h264' ? 'hevc' : 'h264'
    file = undefined
  } else {
    if (reloaded) {
      state.value = 'failed'
      return
    }
    reloaded = true
  }
  retryTimer = setTimeout(() => {
    retryTimer = undefined
    void open()
  }, 3000)
}

function retry() {
  alternate = undefined
  file = undefined
  reloaded = switched = false
  void open()
}

function loaded() {
  const element = video.value
  if (!element) return
  if (resumeAt > 0) element.currentTime = Math.min(resumeAt, element.duration)
  sync()
  missingPicture = undefined
  if (wantsPlayback) void play()
}

function pausedMedia() {
  clearStall()
  const element = video.value
  if (state.value === 'ready' && element && !element.error && !element.ended && element.currentTime < element.duration && !dragging.value) wantsPlayback = false
  sync()
}

function sync() {
  const element = video.value
  if (!element) return
  if (Number.isFinite(element.duration)) duration.value = element.duration
  elapsed.value = element.currentTime
  paused.value = element.paused
}

function progress() {
  sync()
  const element = video.value
  if (!element || element.paused || element.seeking || state.value !== 'ready' ||
      (element.videoWidth && element.videoHeight)) {
    missingPicture = undefined
    return
  }
  const now = performance.now()
  missingPicture ??= {at:now, position:element.currentTime}
  if (now - missingPicture.at >= 750 && element.currentTime > missingPicture.position) fail(true)
}

function beginSeek(event: PointerEvent) {
  if (event.button !== 0) return
  scrubbing = event.pointerId
  dragging.value = true
}
function finishSeek(event: PointerEvent) {
  if (event.pointerId !== scrubbing) return
  scrubbing = undefined
  dragging.value = false
  if (video.value?.ended) ended()
  else updateCountdown()
}
function seekTo(time: number) {
  const element = video.value
  if (!element || !Number.isFinite(element.duration)) return
  const target = Math.max(0, Math.min(element.duration, time))
  const replaying = deadline !== 0 || (wantsPlayback && element.ended)
  element.currentTime = target
  elapsed.value = target
  if (replaying && target < element.duration) {
    stopCountdown()
    void play()
  }
}

function seekKey(event: KeyboardEvent) {
  if (!['ArrowLeft', 'ArrowRight', 'ArrowDown', 'ArrowUp'].includes(event.key) || event.altKey || event.ctrlKey || event.metaKey) return
  event.preventDefault()
  const direction = event.key === 'ArrowLeft' || event.key === 'ArrowDown' ? -1 : 1
  const current = video.value?.currentTime ?? elapsed.value
  seekTo(current + direction * Math.max(.5, duration.value / 100))
}

onMounted(() => {
  streams.value++
  unregisterQuality = registerQualityPicture(() => undefined)
  window.addEventListener('pointerup', finishSeek)
  window.addEventListener('pointercancel', finishSeek)
  document.addEventListener('visibilitychange', updateCountdown)
  window.addEventListener('online', checkBuffer)
  void open()
})
onBeforeUnmount(() => {
  streams.value--
  unregisterQuality?.()
  controller.abort()
  if (video.value) {
    video.value.pause()
    video.value.removeAttribute('src')
    video.value.load()
  }
  clearTimeout(retryTimer)
  clearStall()
  stopCountdown()
  window.removeEventListener('pointerup', finishSeek)
  window.removeEventListener('pointercancel', finishSeek)
  document.removeEventListener('visibilitychange', updateCountdown)
  window.removeEventListener('online', checkBuffer)
})
</script>

<template>
  <div ref="picture" class="hls-player clip-player">
    <video v-show="state !== 'missing' && state !== 'failed'" ref="video" playsinline
      @loadedmetadata="loaded" @timeupdate="progress" @play="started" @playing="clearStall" @waiting="waiting" @pause="pausedMedia"
      @loadeddata="state = 'ready'" @seeked="sync(); ended()" @ended="sync(); ended()" @error="mediaError"/>
    <div v-if="state === 'failed' || state === 'missing'" class="clip-message" role="status">
      <span>{{ state === 'missing' ? t('This clip no longer exists.') : t('Couldn’t play this clip.') }}</span>
      <button v-if="state === 'failed'" class="tile-action" type="button" :aria-label="t('Retry')" :title="t('Retry')" @click="retry">
        <RotateCcw :size="16" aria-hidden="true"/>
      </button>
    </div>
    <button v-if="remaining" class="clip-replay" type="button" :aria-label="t('Replay')" :title="t('Replay')" @click="toggle">
      <RotateCcw aria-hidden="true" />
      <span aria-hidden="true">{{ remaining }}</span>
    </button>
    <button v-if="autoplayMuted && !mutedByWall" class="player-unmute" type="button" :aria-label="t('Unmute')" @click="unmute"><VolumeX :size="16" aria-hidden="true"/></button>
    <div v-if="state === 'ready' || (state === 'loading' && duration)" class="player-controls clip-controls">
      <button class="clip-play" type="button" :disabled="state !== 'ready'" :aria-label="paused ? t('Play') : t('Pause')" @click="toggle">
        <component :is="paused ? Play : Pause" :size="16" aria-hidden="true"/>
      </button>
      <input class="clip-seek" type="range" min="0" :max="duration" step="any" :value="elapsed" :disabled="state !== 'ready'" :aria-label="t('Seek')"
        :aria-valuetext="time(elapsed) + ' / ' + time(duration)" @pointerdown="beginSeek" @keydown="seekKey" @input="seekTo(($event.target as HTMLInputElement).valueAsNumber)">
      <span class="clip-time" aria-hidden="true">{{ time(elapsed) }} / {{ time(duration) }}</span>
      <button class="clip-mute" type="button" :aria-label="silent ? t('Unmute') : t('Mute')" :aria-pressed="silent" :disabled="mutedByWall" @click="muted || !volume || mutedBySelection ? unmute() : muted = true">
        <component :is="silent ? VolumeX : Volume2" :size="16" aria-hidden="true"/>
      </button>
      <input class="clip-volume" type="range" min="0" max="1" step="0.01" :value="volume" :aria-label="t('Volume')"
        @input="setVolume">
      <button v-if="canEnlargePartially" class="larger-action" type="button" :aria-pressed="larger" :aria-label="t('Larger slot')" :title="t('Larger slot')" @click="emit('toggleLarger')"><LargerSlotIcon/></button>
      <button type="button" :disabled="!focused" :aria-label="zoomLabel" :title="zoomTitle" :aria-keyshortcuts="zoomKeys" @click="emit('zoom')">
        <component :is="zoom ? Minimize : Maximize" :size="16" aria-hidden="true"/>
      </button>
    </div>
  </div>
</template>

<style scoped>
.clip-player { container-type:size; }
.clip-player video { object-fit:contain; }
.clip-message { position:absolute; inset:0; display:flex; align-items:center; justify-content:center; gap:4px; padding:4px; text-align:center; color:var(--text); background:var(--video-controls-surface); }
.clip-message button { flex:none; }
.clip-replay { position:absolute; z-index:1; inset:50% auto auto 50%; transform:translate(-50%, -50%); display:grid; place-items:center; inline-size:min(100cqmin, clamp(44px, 28cqmin, 160px)); aspect-ratio:1; min-width:0; min-height:0; overflow:hidden; padding:0; border:0; border-radius:50%; color:var(--accent); background:var(--video-controls-surface); }
.clip-replay svg { width:88%; height:88%; }
.clip-replay span { position:absolute; font-size:min(28cqmin, clamp(12px, 7cqmin, 40px)); line-height:1; font-variant-numeric:tabular-nums; font-weight:700; }
.clip-controls { color:var(--text); }
.clip-controls:is(:hover, :focus-within) { z-index:2; }
.clip-controls .clip-seek { flex:1; margin-inline:0; }
.clip-controls .clip-volume { flex:0 1 54px; margin-inline:0; }
.clip-time { white-space:nowrap; font-variant-numeric:tabular-nums; font-size:11px; }
@container (width < 280px) and (width >= 190px) and (height >= 52px) {
  .clip-controls { display:grid; grid-template-columns:auto auto auto minmax(24px,1fr) auto; }
  .clip-controls:has(.larger-action) { grid-template-columns:auto auto auto minmax(24px,1fr) auto auto; }
  .clip-controls .clip-seek { grid-column:1 / -1; grid-row:1; width:100%; }
  .clip-controls .clip-volume { width:100%; }
}
@container (width < 190px) or (height < 52px) {
  .clip-controls { gap:2px; padding:2px; }
  .clip-controls button { height:22px; padding:0 2px; }
  .clip-controls .clip-mute, .clip-controls .clip-volume, .clip-controls button:not(.clip-play) { display:none; }
  .clip-controls .clip-seek { min-width:24px; }
  .clip-time { font-size:10px; }
}
@container (width < 108px) or (height < 26px) {
  .clip-controls .clip-seek, .clip-controls .clip-time, .player-unmute { display:none; }
  .clip-controls { justify-content:center; padding:0; }
  .clip-controls .clip-play { height:min(22px, 100cqh); width:min(22px, 100cqw); overflow:hidden; }
}
</style>
