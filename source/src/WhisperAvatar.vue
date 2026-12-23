<script setup lang="ts">
import { ref, watch } from 'vue'

const props = defineProps<{ initial: string; url?: string }>()
const source = ref('')
const loaded = ref(false)
watch(() => props.url, url => {
  loaded.value = false
  source.value = url?.replace(/-profile_image-300x300(?=\.(?:png|jpe?g|webp)$)/, '-profile_image-70x70') ?? ''
}, { immediate: true })
function fallback() {
  loaded.value = false
  source.value = props.url && source.value !== props.url ? props.url : ''
}
</script>

<template>
  <span class="whisper-avatar" aria-hidden="true">
    <span v-if="!loaded">{{ initial }}</span>
    <img v-if="source" :class="{ loaded }" :key="source" alt="" loading="lazy" referrerpolicy="no-referrer" :src="source" @load="loaded = true" @error="fallback">
  </span>
</template>
