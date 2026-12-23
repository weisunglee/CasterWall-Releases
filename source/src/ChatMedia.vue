<script setup lang="ts">
import { ref, watch } from 'vue'
const props = defineProps<{ text: string; image: string; fallback?: string; large?: boolean }>()
const source = ref<string | undefined>(props.image)
watch(() => props.image, image => { source.value = image })
function failed() {
  source.value = source.value === props.image ? props.fallback : undefined
}
</script>

<template>
  <img v-if="source" :src="source" :alt="text" :title="text" class="chat-media" :class="{ 'chat-media-large': large }"
    loading="lazy" decoding="async" referrerpolicy="no-referrer" @error="failed">
  <span v-else>{{ text }}</span>
</template>
