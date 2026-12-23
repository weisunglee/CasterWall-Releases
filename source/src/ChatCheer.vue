<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { cheerImage, type Cheer } from './cheermotes'
import { t } from './i18n'

const props = defineProps<{ text: string; cheer: Cheer }>()
const element = ref<HTMLElement>()
const theme = ref<'light' | 'dark'>('dark')
const failed = ref(false)
watch(element, node => {
  if (node) theme.value = getComputedStyle(node).colorScheme === 'light' ? 'light' : 'dark'
}, { flush: 'post' })
const still = computed(() => cheerImage(props.cheer.tier, theme.value, 'static'))
const animated = computed(() => cheerImage(props.cheer.tier, theme.value, 'animated'))
watch([still, animated], () => { failed.value = false })
const label = computed(() => {
  const { name, amount } = props.cheer
  return amount === 1
    ? t('{name} · {amount} Bit', { name, amount })
    : t('{name} · {amount} Bits', { name, amount })
})
const color = computed(() => /^#[0-9a-f]{6}$/i.test(props.cheer.tier.color) ? props.cheer.tier.color : undefined)
</script>

<template>
  <span ref="element" class="chat-cheer" :title="label">
    <template v-if="!failed && still.src">
      <picture>
        <source v-if="animated.src" media="(prefers-reduced-motion: no-preference)" :srcset="animated.srcset">
        <img class="chat-media" :src="still.src" :srcset="still.srcset" :alt="cheer.name"
          loading="lazy" decoding="async" referrerpolicy="no-referrer" @error="failed = true">
      </picture>
      <span :style="{ color }">{{ cheer.amount }}</span>
    </template>
    <template v-else>{{ text }}</template>
  </span>
</template>

<style scoped>
.chat-cheer { white-space: nowrap; }
.chat-cheer picture { margin-inline-end: .2em; }
</style>
