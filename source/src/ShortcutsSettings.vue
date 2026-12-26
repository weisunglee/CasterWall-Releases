<script setup lang="ts">
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import { Delete } from 'pulsoicon-vue/icons/delete'
import { Lock } from 'pulsoicon-vue/icons/lock'
import { RotateCcw } from 'pulsoicon-vue/icons/rotate-ccw'
import { X } from 'pulsoicon-vue/icons/x'
import EditAction from './EditAction.vue'
import { t } from './i18n'
import { playerAvailable, playerPreferences, saveShortcutBindings } from './player'
import { binding, chordFor, chordProblem, combinationUnavailable, composingKey, eventChordProblem, fixedShortcutGroups, heldModifiers, macShortcuts, sameChord, shortcutGroups, shortcutLabels, shortcutLegend, storedBinding, writeBinding, type Chord, type ChordProblem, type ShortcutAction } from './shortcuts'

const actions = shortcutGroups.flatMap(group => [...group.actions])
const recording = ref<ShortcutAction>()
const problem = ref('')
const held = ref('')
const problemRow = ref<ShortcutAction>()
const status = ref('')
const confirm = ref(false)
const recordButton = new Map<ShortcutAction, HTMLButtonElement>()
const resetAll = ref<HTMLButtonElement>()
const cancelAll = ref<InstanceType<typeof EditAction>>()
let composing = false
const current = (action:ShortcutAction) => storedBinding(playerPreferences.value.shortcuts,action)
const keyLabel = (action:ShortcutAction) => {
  const chord = current(action)
  return chord ? shortcutLegend(chord) : t('Unassigned')
}
const actionLabel = (label:string, action:ShortcutAction) => t('{a} {b}', {a:label,b:t(shortcutLabels[action])})
const defaults = (action:ShortcutAction) => binding(undefined,action)
const hasOverride = (action:ShortcutAction) => !sameChord(current(action),defaults(action))

function problemLabel(chord:Chord, problem:ChordProblem) {
  return t(problem.message,{a:shortcutLegend(chord),b:problem.action ? t(problem.action) : ''})
}

function savedProblem(action:ShortcutAction) {
  const chord = current(action)
  const reason = chord && chordProblem(action,chord)
  return chord && reason ? problemLabel(chord,reason) : ''
}

function stop() {
  recording.value = undefined
  held.value = ''
  problem.value = ''
  problemRow.value = undefined
  composing = false
}

function record(action:ShortcutAction) {
  stop()
  confirm.value = false
  status.value = ''
  recording.value = action
  recordButton.get(action)?.focus()
}

function assign(action:ShortcutAction, chord:Chord | null, resetting = false) {
  const other = chord && actions.find(item => item !== action && sameChord(current(item),chord))
  if (other && chord) {
    problemRow.value = action
    problem.value = t('{a} is already used by {b}.', {a:shortcutLegend(chord),b:t(shortcutLabels[other])})
    if (resetting) recording.value = undefined
    return
  }
  saveShortcutBindings(writeBinding(playerPreferences.value.shortcuts?.bindings ?? {},action,chord))
  stop()
  status.value = t('Shortcut updated.')
  recordButton.get(action)?.focus()
}

function keys(event:KeyboardEvent, action:ShortcutAction) {
  if (recording.value !== action || !event.isTrusted || (event.key !== 'Dead' && (composing || composingKey(event)))) return
  if (event.key === 'Tab' && !event.ctrlKey && !event.altKey && !event.metaKey) return stop()
  event.preventDefault()
  event.stopPropagation()
  const plain = !event.shiftKey && !event.ctrlKey && !event.metaKey && !event.altKey
  if (plain && event.key === 'Escape') return stop()
  if (['Shift','Control','Alt','Meta','OS'].includes(event.key)) {
    held.value = heldModifiers(event)
    problem.value = ''
    return
  }
  if (event.repeat || event.getModifierState('AltGraph')) return
  if (plain && ['Backspace','Delete'].includes(event.key)) return assign(action,null)
  const chord = chordFor(event)
  const reason = event.key === 'Dead' ? combinationUnavailable : chordProblem(action,chord) ?? eventChordProblem(chord,event)
  if (reason) {
    problemRow.value = action
    problem.value = problemLabel(chord,reason)
    return
  }
  assign(action,chord)
}

function endConfirm(reset = false) {
  if (reset) {
    saveShortcutBindings({})
    status.value = t('All shortcuts reset.')
  }
  confirm.value = false
  nextTick(() => reset ? recordButton.get(actions[0])?.focus() : resetAll.value?.focus())
}

function beginConfirm() {
  stop()
  confirm.value = true
  nextTick(() => cancelAll.value?.$el.focus())
}

function clickAway(event:PointerEvent) {
  if (recording.value && event.target instanceof Element && !event.target.closest('.shortcut-recording-action, .shortcut-reset-action') && !recordButton.get(recording.value)?.contains(event.target)) stop()
}
onMounted(() => {
  window.addEventListener('blur',stop)
  window.addEventListener('pointerdown',clickAway,true)
})
onBeforeUnmount(() => {
  window.removeEventListener('blur',stop)
  window.removeEventListener('pointerdown',clickAway,true)
})
</script>

<template>
  <div class="shortcut-settings">
    <Teleport defer to="#shortcut-heading-actions">
    <div class="shortcut-reset" @keydown.esc="confirm && ($event.stopPropagation(), endConfirm())">
      <template v-if="confirm">
        <span>{{ t('Reset all shortcuts?') }}</span>
        <EditAction ref="cancelAll" @click="endConfirm()"/>
        <EditAction save :label="t('Confirm reset')" @click="endConfirm(true)"/>
      </template>
      <button v-else ref="resetAll" type="button" :title="t('Reset all shortcuts')" :aria-label="t('Reset all shortcuts')" :disabled="!playerAvailable || !actions.some(hasOverride)" @click="beginConfirm">
        <RotateCcw :size="16" aria-hidden="true"/>
      </button>
    </div>
    </Teleport>
    <template v-for="group in shortcutGroups" :key="group.label">
      <h2>{{ t(group.label) }}</h2>
      <div class="group">
        <div v-for="action in group.actions" :key="action" class="row shortcut-row" @click.self="playerAvailable && record(action)">
          <div class="shortcut-name" @click="playerAvailable && record(action)">
            {{ t(shortcutLabels[action]) }}
            <p v-if="recording === action && !problem">{{ macShortcuts ? t('Delete clears · Esc cancels') : t('Backspace clears · Esc cancels') }}</p>
            <p v-if="problem && problemRow === action" class="shortcut-error" role="alert">{{ problem }}</p>
            <p v-else-if="recording !== action && savedProblem(action)" class="shortcut-error">{{ savedProblem(action) }}</p>
          </div>
          <span :id="'shortcut-key-' + action" class="visually-hidden">{{ keyLabel(action) }}</span>
          <div class="shortcut-controls">
            <button :ref="el => el ? recordButton.set(action, el as HTMLButtonElement) : recordButton.delete(action)" type="button"
              class="shortcut-record" :class="{recording:recording === action}" :disabled="!playerAvailable"
              :aria-label="actionLabel(t('Record shortcut'),action)" :aria-describedby="'shortcut-key-' + action" :aria-pressed="recording === action"
              @click="record(action)" @blur="recording === action && stop()" @keydown="keys($event,action)" @keyup="recording === action && (held = heldModifiers($event))"
              @compositionstart="composing = true" @compositionend="composing = false">
              <span v-if="recording === action">{{ held || t('Press a key…') }}</span>
              <kbd v-else-if="current(action)">{{ shortcutLegend(current(action)!) }}</kbd>
              <span v-else>{{ t('Unassigned') }}</span>
            </button>
            <template v-if="recording === action">
              <button v-if="current(action)" class="shortcut-recording-action" type="button" tabindex="-1" :title="t('Clear shortcut')" :aria-label="actionLabel(t('Clear shortcut'),action)" @pointerdown.prevent @click="assign(action,null)">
                <Delete :size="16" aria-hidden="true"/>
              </button>
              <button class="shortcut-recording-action" type="button" tabindex="-1" :title="t('Cancel')" :aria-label="actionLabel(t('Cancel'),action)" @pointerdown.prevent @click="stop">
                <X :size="16" aria-hidden="true"/>
              </button>
            </template>
            <button v-else-if="hasOverride(action)" class="shortcut-reset-action" type="button" :disabled="!playerAvailable" :title="t('Reset shortcut')" :aria-label="actionLabel(t('Reset shortcut'),action)" @pointerdown.prevent @click="assign(action,defaults(action),true)">
              <RotateCcw :size="16" aria-hidden="true"/>
            </button>
            <span v-else class="shortcut-reset-space" aria-hidden="true"></span>
          </div>
        </div>
      </div>
    </template>
    <template v-for="[title, rows] in fixedShortcutGroups" :key="title">
      <h2>{{ t(title) }}</h2>
      <div class="group">
        <div v-for="[label,key] in rows" :key="label" class="row">
          <span>{{ t(label) }}</span>
          <div class="shortcut-controls"><kbd>{{ key }}</kbd><span class="shortcut-fixed" :title="t('Fixed')" role="img" :aria-label="t('Fixed')"><Lock :size="13" aria-hidden="true"/></span></div>
        </div>
      </div>
    </template>
    <p class="visually-hidden" role="status">{{ status }}</p>
  </div>
</template>

<style scoped>
.shortcut-reset, .shortcut-controls, .shortcut-fixed { display:flex; align-items:center; gap:6px; }
.shortcut-reset { justify-content:flex-end; min-height:34px; }
.shortcut-controls { flex:none; }
.shortcut-name { cursor:pointer; }
.shortcut-settings .row { min-height:42px; padding-block:6px; gap:8px; }
:is(.shortcut-settings,.shortcut-reset) button:not(.edit-action) { display:inline-flex; align-items:center; justify-content:center; gap:6px; min-height:28px; padding:3px 6px; border:0; color:var(--muted); background:transparent; border-radius:6px; }
:is(.shortcut-settings,.shortcut-reset) button:disabled { opacity:.45; }
.shortcut-settings button.recording { color:var(--accent); outline:1px solid var(--accent); background:var(--settings-selected-surface); }
.shortcut-settings kbd { display:inline-block; text-align:center; white-space:nowrap; min-width:28px; padding:2px 7px; color:var(--text); font-size:13px; border-radius:6px; background:var(--settings-search-surface); border:1px solid var(--settings-search-border); }
.shortcut-settings .shortcut-error { color:var(--danger); }
.shortcut-reset-space { width:28px; }
.shortcut-fixed { color:var(--muted); font-size:12px; }
</style>
