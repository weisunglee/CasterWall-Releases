<script setup lang="ts">
import { nextTick, ref } from 'vue'
import { Check } from 'pulsoicon-vue/icons/check'
import { Pencil } from 'pulsoicon-vue/icons/pencil'
import { t } from './i18n'
import { currentWallNumber as number, wallName } from './wallNames'

defineProps<{ ready: boolean }>()
const editing = ref(false)
const draft = ref('')
const input = ref<HTMLInputElement>()
const button = ref<HTMLButtonElement>()

async function edit() {
  draft.value = wallName(number)
  editing.value = true
  await nextTick()
  input.value?.focus()
  input.value?.select()
}

async function finish(save: boolean, focus = false) {
  if (!editing.value) return
  editing.value = false
  if (save && draft.value !== wallName(number)) window.casterRenameWall?.(draft.value)
  if (focus) {
    await nextTick()
    button.value?.focus()
  }
}

function key(event: KeyboardEvent) {
  if (!editing.value || event.isComposing || !['Enter', 'Escape'].includes(event.key)) return
  event.preventDefault()
  event.stopPropagation()
  void finish(event.key === 'Enter', true)
}

function blur(event: FocusEvent) {
  if (event.target === button.value || (event.target instanceof Element && event.target.matches('.wall-name-edit'))) return
  if (event.relatedTarget instanceof Node && (event.currentTarget as HTMLElement).contains(event.relatedTarget)) return
  void finish(true)
}
</script>

<template>
  <div class="wall-name" @focusout="blur" @keydown="key">
    <template v-if="editing">
      <input ref="input" v-model="draft" type="text" maxlength="48" :aria-label="t('Rename stream wall')">
      <button type="button" :aria-label="t('Save wall name')" :title="t('Save wall name')" @pointerdown.prevent @click="finish(true, true)">
        <Check :size="14" aria-hidden="true"/>
      </button>
    </template>
    <button v-else ref="button" type="button" class="wall-name-edit" :disabled="!ready" :title="wallName(number)"
      :aria-label="t('Rename stream wall {a}', { a: wallName(number) })" @click="edit">
      <span>{{ wallName(number) }}</span><Pencil :size="14" aria-hidden="true"/>
    </button>
  </div>
</template>

<style scoped>
.wall-name { display: flex; align-items: center; gap: 4px; flex: 0 1 auto; min-width: 4em; max-width: var(--wall-name-max-width, 180px); }
.wall-name button { display: flex; align-items: center; gap: 6px; min-width: 0; }
.wall-name-edit { font-weight: 600; }
.wall-name-edit span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.wall-name-edit svg { flex-shrink: 0; opacity: 0; }
.wall-name-edit:is(:hover, :focus-visible) svg { opacity: 1; }
.wall-name input { width: 100%; min-width: 0; border: 1px solid var(--accent); border-radius: 4px; padding: 3px 6px; }
</style>
