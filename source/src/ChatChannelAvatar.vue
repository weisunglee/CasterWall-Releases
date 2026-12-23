<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { Check } from 'pulsoicon-vue/icons/check'
import { t } from './i18n'

const props = defineProps<{ name: string; avatar?: string; pending?: boolean; present?: boolean; patrol?: boolean; unavailable?: boolean }>()
const emit = defineEmits<{ add: [] }>()
const failed = ref(false)
watch(() => props.avatar, () => { failed.value = false })
const blocked = computed(() => props.patrol || props.present || props.unavailable)
const label = computed(() => props.patrol ? t('Patrol running') : props.present ? t('Already on wall') : t('Add to wall'))
</script>

<template>
  <button type="button" class="chat-channel-avatar" :class="{patrol}" :aria-disabled="!!blocked" :aria-label="label"
    @click="!blocked && emit('add')">
    <span class="channel-avatar-image" aria-hidden="true">
      <img v-if="avatar && !failed" :src="avatar" alt="" referrerpolicy="no-referrer" @error="failed = true">
      <span v-else-if="!pending || failed">{{ name.slice(0, 1) }}</span>
    </span>
    <Check v-if="present" class="channel-avatar-check" :animated="false" :size="13" aria-hidden="true"/>
    <span class="channel-avatar-tip" aria-hidden="true">{{ label }}</span>
  </button>
</template>
