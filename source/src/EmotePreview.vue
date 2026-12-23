<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref } from 'vue'
import { Check } from 'pulsoicon-vue/icons/check'
import { Copy } from 'pulsoicon-vue/icons/copy'
import { X } from 'pulsoicon-vue/icons/x'
import { t } from './i18n'
import type { Media } from './ChatLine.vue'
import ChatMedia from './ChatMedia.vue'
import { chatPreferencesReady, preferences, savePreferences } from './chatPreferences'

const dialog = ref<HTMLDialogElement>()
const enlarged = ref<Media>()
let drag: { id: number; dx: number; dy: number } | undefined
let backdrop = false
const feedback = ref<'copied' | 'failed'>()
const copyLabel = computed(() => feedback.value === 'copied' ? t('Emote code copied') : t('Copy emote code'))
let feedbackTimer: ReturnType<typeof setTimeout>
let copyAttempt = 0

function resetCopy() {
  copyAttempt++
  clearTimeout(feedbackTimer)
  feedback.value = undefined
}

async function copy() {
  const code = enlarged.value?.text.trim()
  if (!code) return
  const attempt = ++copyAttempt
  try {
    await navigator.clipboard.writeText(code)
    if (attempt !== copyAttempt) return
    feedback.value = 'copied'
  } catch {
    if (attempt !== copyAttempt) return
    feedback.value = 'failed'
  }
  clearTimeout(feedbackTimer)
  feedbackTimer = setTimeout(() => feedback.value = undefined, 2000)
}

function move(x: number, y: number) {
  const el = dialog.value!
  const { width, height } = el.getBoundingClientRect()
  el.style.margin = '0'
  el.style.left = Math.max(0, Math.min(x, innerWidth - width)) + 'px'
  el.style.top = Math.max(0, Math.min(y, innerHeight - height)) + 'px'
}

function fit() {
  const el = dialog.value
  if (!el?.open || !el.style.left) return
  const { x, y } = el.getBoundingClientRect()
  move(x, y)
}
const observer = new ResizeObserver(fit)

async function open(part: Media) {
  resetCopy()
  enlarged.value = part
  await nextTick()
  const el = dialog.value
  if (!el) return
  el.style.removeProperty('margin')
  el.style.removeProperty('left')
  el.style.removeProperty('top')
  el.showModal()
  const position = preferences.value.emote_position
  if (position) move(...position)
  observer.observe(el)
  window.addEventListener('resize', fit)
}
defineExpose({ open })

function stop() {
  resetCopy()
  drag = undefined
  backdrop = false
  observer.disconnect()
  window.removeEventListener('resize', fit)
}
onBeforeUnmount(stop)

function close() {
  const el = dialog.value!
  const { x, y } = el.getBoundingClientRect()
  stop()
  el.close()
  const previous = preferences.value.emote_position
  const left = Math.round(x)
  const top = Math.round(y)
  if (previous?.[0] === left && previous[1] === top) return
  preferences.value.emote_position = [left, top]
  if (chatPreferencesReady.value) savePreferences()
}

function outside(event: MouseEvent) {
  const rect = dialog.value!.getBoundingClientRect()
  return event.clientX < rect.left || event.clientX >= rect.right ||
    event.clientY < rect.top || event.clientY >= rect.bottom
}

function start(event: PointerEvent) {
  if (!event.isPrimary || event.button !== 0 || drag) return
  backdrop = outside(event)
  if (backdrop || (event.target as Element).closest('button')) return
  const el = dialog.value!
  const { x, y } = el.getBoundingClientRect()
  el.setPointerCapture(event.pointerId)
  drag = { id: event.pointerId, dx: event.clientX - x, dy: event.clientY - y }
}

function update(event: PointerEvent) {
  if (drag?.id === event.pointerId) move(event.clientX - drag.dx, event.clientY - drag.dy)
}

function end(event: PointerEvent) {
  if (drag?.id === event.pointerId) drag = undefined
  if (event.type === 'pointercancel') backdrop = false
}
</script>

<template>
  <dialog ref="dialog" class="about-dialog emote-preview" :aria-label="t('Enlarge emote')"
    @keydown.esc.stop @cancel.prevent="close" @click.stop="backdrop && outside($event) && close()"
    @pointerdown="start" @pointermove="update" @pointerup="end" @pointercancel="end" @lostpointercapture="end"
    @dragstart.prevent>
    <div class="emote-actions">
      <span role="status" :class="{ 'visually-hidden': feedback !== 'failed' }">{{ feedback === 'failed' ? t('Could not copy the emote code') : feedback ? copyLabel : '' }}</span>
      <button type="button" class="tile-action" :aria-label="copyLabel" :title="copyLabel" @click.stop="copy">
        <Check v-if="feedback === 'copied'" :size="16"/><Copy v-else :size="16"/>
      </button>
      <button autofocus type="button" class="emote-close" :aria-label="t('Close')" :title="t('Close')" @click.stop="close"><X :size="19"/></button>
    </div>
    <ChatMedia v-if="enlarged?.image" :text="enlarged.text" :image="enlarged.image" :fallback="enlarged.fallback" large />
  </dialog>
</template>
