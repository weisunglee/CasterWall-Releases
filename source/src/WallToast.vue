<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import { X } from 'pulsoicon-vue/icons/x'
import { Lock } from 'pulsoicon-vue/icons/lock'
import { layoutLockStatus, type GrabNotice, type Notice } from './notifications'
import { t } from './i18n'

const props = defineProps<{ item: Notice; grab?: GrabNotice }>()
const emit = defineEmits<{ close: []; select: [] }>()
const card = ref<HTMLElement>()
const dragging = ref(false)
let pressed = false

function grabChannel(event: PointerEvent) {
  const source = event.currentTarget as HTMLElement
  let leftCard = false
  if (!props.grab?.(event, props.item, {
    start: () => { dragging.value = true },
    allowsTarget({x,y}) {
      if (leftCard) return true
      const bounds = card.value?.getBoundingClientRect()
      leftCard = !!bounds && (x < bounds.left || x >= bounds.right || y < bounds.top || y >= bounds.bottom)
      return leftCard
    },
    finish(placed, dragged, pointer) {
      pressed = false
      dragging.value = false
      if (dragged && document.activeElement === source) source.blur()
      if (!placed) void nextTick(() => {
        const hit = document.elementFromPoint(pointer.x,pointer.y)
        resume(dragged && !card.value?.contains(hit))
      })
    },
  })) return
  pressed = true
  pause()
}

let remaining = 2600
let started = 0
let timer: number | undefined
function pause() {
  if (timer === undefined) return
  clearTimeout(timer)
  timer = undefined
  remaining -= performance.now() - started
}
function resume(pointerOutside = false) {
  if (pressed || !card.value || timer !== undefined ||
      card.value.matches(':focus-within') || (!pointerOutside && card.value.matches(':hover'))) return
  started = performance.now()
  timer = window.setTimeout(() => emit('close'), remaining)
}
function blur() { queueMicrotask(resume) }
onMounted(resume)
onBeforeUnmount(pause)
</script>

<template>
  <div ref="card" class="wall-toast" :class="{ dragging }" role="status" :data-notice-id="item.id" @mouseenter="pause" @mouseleave="resume(true)"
    @focusin="pause" @focusout="blur" @keydown.esc.prevent.stop="emit('close')">
    <button v-if="item.channel" class="live-toast" :class="{ 'notice-grab': grab }" @pointerdown="grabChannel" @dragstart.prevent @click="emit('select')">
      <img v-if="item.channel?.avatar" :src="item.channel.avatar" alt="" width="32" height="32" draggable="false">
      <span>{{ item.text }}<small>{{ t('Click to add to the stream wall') }}</small></span>
    </button>
    <template v-else>
      <Lock v-if="item.status === layoutLockStatus" class="layout-lock-icon" :size="16" aria-hidden="true"/>
      <span>{{ item.text }}</span>
    </template>
    <b v-if="item.count > 1">×{{ item.count }}</b>
    <button :aria-label="t('Close')" @click="emit('close')"><X :size="16"/></button>
  </div>
</template>

<style scoped>
.wall-toast { bottom:min(46px,30%); z-index:7; max-height:calc(70% - 6px); overflow:auto; padding:7px 8px 7px 14px; }
.layout-lock-icon { flex:none; color:var(--accent); }
span { min-width:0; overflow-wrap:anywhere; }
button { display:flex; gap:8px; align-items:center; padding:4px; min-width:0; background:transparent; border:0; color:inherit; font:inherit; text-align:left; }
button:last-child { flex:none; color:var(--muted); }
button:hover,b { color:var(--accent); }
img { border-radius:50%; }
small { display:block; color:var(--muted); }
.wall-toast.dragging { pointer-events:none; }
</style>
