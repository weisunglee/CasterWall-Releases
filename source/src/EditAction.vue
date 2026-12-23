<script setup lang="ts">
import { computed } from 'vue'
import { Check } from 'pulsoicon-vue/icons/check'
import { X } from 'pulsoicon-vue/icons/x'
import { t } from './i18n'

const props = defineProps<{ save?:boolean; label?:string }>()
const label = computed(() => props.label ?? (props.save ? t('Save') : t('Cancel')))
</script>

<template>
  <button class="edit-action" :class="{primary:save}" :type="save ? 'submit' : 'button'" :aria-label="label" :title="label">
    <slot><component :is="save ? Check : X" :size="19" :stroke-width="2.2" aria-hidden="true"/></slot>
  </button>
</template>

<style scoped>
button.edit-action { display:inline-grid; place-items:center; flex:none; vertical-align:middle; width:34px; height:34px; padding:0; border:1px solid var(--edit-action-border); border-radius:6px; color:var(--control-text); background:var(--edit-action-surface); }
button.edit-action.primary { color:var(--accent); background:var(--edit-primary-surface); border-color:var(--edit-primary-border); }
button.edit-action:enabled:hover { background:var(--edit-action-hover); color:var(--tooltip-text); }
button.edit-action.primary:enabled:hover { background:var(--edit-primary-hover); color:var(--accent); }
button.edit-action:focus-visible { outline:2px solid var(--accent); outline-offset:2px; }
button.edit-action:disabled { opacity:.45; cursor:default; }
</style>
