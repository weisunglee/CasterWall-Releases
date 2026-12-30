<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { Volume2 } from 'pulsoicon-vue/icons/volume-2'
import { VolumeX } from 'pulsoicon-vue/icons/volume-x'
import { accessibleShortcut, shortcutTitle } from './shortcuts'
import { masterVolume, wallBinding } from './player'
import { zoomed } from './playback'
import { t } from './i18n'

const props = defineProps<{ disabled:boolean; muted:boolean }>()
const emit = defineEmits<{ toggle:[]; volume:[value:number] }>()
const button = ref<HTMLButtonElement>()
const control = ref<HTMLElement>()
const open = ref(false)
const position = ref<Record<string,string>>({})
const level = computed(() => props.muted ? 0 : masterVolume.value)
const action = computed(() => props.muted ? t('Unmute all') : t('Mute all'))
let dragging = false
let closeTimer: number | undefined

watch(zoomed, () => {
  dragging = false
  open.value = false
})
function place() {
  if (!button.value || !open.value) return
  const box = button.value.getBoundingClientRect()
  const before = box.left >= innerWidth - box.right
  position.value = {
    '--panel-left':Math.max(6, Math.min(box.x + box.width / 2 - 104, innerWidth - 214)) + 'px',
    '--panel-top':box.bottom + 'px',
    '--inline-width':Math.min(208, (before ? box.left : innerWidth - box.right) - 6) + 'px',
    '--inline-left':(before ? Math.max(6,box.left - 208) : box.right) + 'px',
    '--inline-top':box.top + 'px',
  }
}
function show() {
  if (props.disabled) return
  clearTimeout(closeTimer)
  open.value = true
  place()
}
function leave() {
  if (!dragging && !control.value?.matches(':hover, :has(:focus-visible)')) open.value = false
}
function pointerLeave() {
  clearTimeout(closeTimer)
  closeTimer = window.setTimeout(leave,180)
}
function blur(event:FocusEvent) {
  if (event.relatedTarget instanceof Node && control.value?.contains(event.relatedTarget)) return
  queueMicrotask(leave)
}
function release() {
  if (!dragging) return
  dragging = false
  leave()
}
function escape(event:KeyboardEvent) {
  if (event.key !== 'Escape' || !open.value) return
  dragging = false
  event.preventDefault()
  event.stopPropagation()
  if (control.value?.contains(document.activeElement)) button.value?.focus()
  open.value = false
}
onMounted(() => {
  window.addEventListener('keydown',escape,true)
  window.addEventListener('pointerup',release)
  window.addEventListener('pointercancel',release)
  window.addEventListener('resize',place)
  window.addEventListener('scroll',place,true)
})
onBeforeUnmount(() => {
  clearTimeout(closeTimer)
  window.removeEventListener('keydown',escape,true)
  window.removeEventListener('pointerup',release)
  window.removeEventListener('pointercancel',release)
  window.removeEventListener('resize',place)
  window.removeEventListener('scroll',place,true)
})
</script>

<template>
  <div ref="control" class="master-volume" @pointerenter="show" @pointerleave="pointerLeave" @focusin="show" @focusout="blur">
    <button ref="button" type="button" class="mute-layout" :disabled="disabled" :aria-pressed="muted" :title="shortcutTitle(action,wallBinding('mute'))" :aria-keyshortcuts="accessibleShortcut(wallBinding('mute'))" :aria-label="action" @click="emit('toggle')">
      <component :is="muted ? VolumeX : Volume2" :size="18" aria-hidden="true"/>
    </button>
    <div v-if="open" class="master-panel" :style="position">
      <label>
        <input type="range" min="0" max="100" step="1" :value="level" :style="{'--level':level + '%'}" :aria-label="t('Master volume')" :aria-valuetext="level + '%'"
          @pointerdown="dragging = true" @input="emit('volume', ($event.target as HTMLInputElement).valueAsNumber)">
        <output>{{ level }}%</output>
      </label>
    </div>
  </div>
</template>

<style scoped>
.master-volume { flex:none; }
.master-panel { position:fixed; left:var(--panel-left); top:var(--panel-top); z-index:100; width:min(208px, 100vw - 12px); padding-top:6px; }
label {
  display:flex; align-items:center; gap:10px; padding:10px 12px;
  background:var(--sidebar); border:1px solid var(--border); border-radius:8px;
  box-shadow:0 5px 18px var(--overlay);
}
:global(.workspace:has(.frame-surface) .master-panel) {
  left:var(--inline-left);
  top:var(--inline-top);
  width:var(--inline-width);
  padding-top:0;
}
:global(.workspace:has(.frame-surface) .master-panel label) {
  height:28px;
  padding-block:0;
  box-shadow:none;
}
input {
  appearance:none; min-width:0; flex:1; margin:0; padding:0; height:20px; border:0; cursor:pointer;
  background:linear-gradient(to right, var(--accent) var(--level), var(--volume-track) var(--level)) center / 100% 4px no-repeat;
}
input::-webkit-slider-thumb {
  appearance:none; width:14px; height:14px; border-radius:50%; background:var(--accent);
}
output { width:4.5ch; text-align:right; font-size:13px; font-variant-numeric:tabular-nums; }
</style>
