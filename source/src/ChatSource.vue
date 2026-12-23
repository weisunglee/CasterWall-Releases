<script setup lang="ts">
import { computed, ref } from 'vue'
import { t } from './i18n'
import { missingAvatar, sourceProfile, type Source } from './chatSources'

const props = defineProps<{ source: Source }>()
const entry = computed(() => sourceProfile(props.source.id))
const profile = computed(() => entry.value.value)
const name = computed(() => props.source.name || profile.value?.name || '#' + props.source.id)
const label = computed(() => t('Source channel: {a}', { a: name.value }))
const tip = ref<{left:string;top:string}>()
function show(event: MouseEvent) {
  const rect = (event.currentTarget as HTMLElement).getBoundingClientRect()
  tip.value = { left: Math.max(4, Math.min(rect.left, innerWidth - 228)) + 'px', top: (rect.top > 40 ? rect.top - 34 : rect.bottom + 4) + 'px' }
}
</script>

<template>
  <span class="chat-source" role="img" :aria-label="label" @mouseenter="show" @mouseleave="tip = undefined">
    <img v-if="profile?.avatar" :src="profile.avatar" alt="" referrerpolicy="no-referrer" @error="missingAvatar(source.id, profile.avatar)">
    <span v-else aria-hidden="true">{{ name.startsWith('#') ? source.id.slice(-2) : Array.from(name)[0] }}</span>
    <Teleport v-if="tip" to="body"><span class="source-tip" :style="tip" aria-hidden="true">{{ label }}</span></Teleport>
  </span>
</template>

<style scoped>
.chat-source { display:inline-block; width:16px; height:16px; vertical-align:-3px; margin-inline-end:4px; border-radius:50%; overflow:hidden; background:var(--chat-source-surface); color: var(--tooltip-text); font-size:10px; line-height:16px; text-align:center; }
.chat-source img { display:block; width:100%; height:100%; object-fit:cover; }
.source-tip { position:fixed; z-index:10000; pointer-events:none; max-width:min(220px,95vw); overflow-wrap:anywhere; background:var(--tooltip-surface); border:1px solid var(--tooltip-border); color: var(--tooltip-text); font-size:13px; line-height:1.4; padding:4px 8px; border-radius:5px; box-shadow:0 2px 8px var(--shadow-medium); }
</style>
