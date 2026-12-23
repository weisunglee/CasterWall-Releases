<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import { Check } from 'pulsoicon-vue/icons/check'
import { Copy } from 'pulsoicon-vue/icons/copy'
import { t } from './i18n'

const props = defineProps<{ sha256?:string|null }>()
const state = ref<'idle'|'copied'|'failed'>('idle')
const label = computed(() => state.value === 'copied' ? t('Copied SHA-256.') : t('Copy package SHA-256'))
let feedbackTimer: ReturnType<typeof setTimeout> | undefined
let generation = 0

onBeforeUnmount(() => {
  generation++
  clearTimeout(feedbackTimer)
})

async function copy() {
  if (!props.sha256) return
  const current = ++generation
  try {
    await navigator.clipboard.writeText(props.sha256)
    if (current !== generation) return
    clearTimeout(feedbackTimer)
    state.value = 'copied'
    feedbackTimer = setTimeout(() => state.value = 'idle', 2000)
  } catch {
    if (current !== generation) return
    clearTimeout(feedbackTimer)
    state.value = 'failed'
  }
}
</script>

<template>
  <section class="plugin-checksum">
    <h2>{{ t('Original package SHA-256') }}</h2>
    <template v-if="sha256">
      <div>
        <code>{{ sha256 }}</code>
        <button type="button" :title="label" :aria-label="label" @click="copy">
          <Check v-if="state === 'copied'" :size="17" aria-hidden="true"/>
          <Copy v-else :size="17" aria-hidden="true"/>
        </button>
      </div>
      <span v-if="state === 'failed'" role="alert">{{ t('Could not copy SHA-256. Select the value and copy it manually.') }}</span>
    </template>
    <p v-else>{{ t('No record. Add the plugin again to record its SHA-256.') }}</p>
  </section>
</template>

<style scoped>
.plugin-checksum div { display:flex; align-items:center; gap:10px; }
.plugin-checksum code { min-width:0; overflow-wrap:anywhere; user-select:text; -webkit-user-select:text; font:13px/1.5 ui-monospace, SFMono-Regular, Consolas, monospace; }
.plugin-checksum button { flex:none; display:grid; place-items:center; padding:6px 8px; }
.plugin-checksum button:focus-visible { outline:2px solid var(--accent); outline-offset:2px; }
.plugin-checksum span { color:var(--accent); font-size:13px; }
</style>
