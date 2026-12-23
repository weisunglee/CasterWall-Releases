<script setup lang="ts">
import { computed, watch } from 'vue'
import { useChoiceMenu } from './useChoiceMenu'
import { t } from './i18n'

const props = defineProps<{ levels: { index: number; name: string }[]; level: number; disabled: boolean; title: string }>()
const emit = defineEmits<{ choose: [index: number] }>()
const options = computed(() => [{ index: -1, name: t('auto') }, ...props.levels])
const { id, trigger, list, open, active, close, show, choose, keydown } = useChoiceMenu({
  disabled: () => props.disabled,
  selected: () => props.level + 1,
  count: () => options.value.length,
  choose: i => emit('choose', options.value[i].index),
})
watch(() => [props.disabled, props.levels, props.level], close)
</script>

<template>
  <button ref="trigger" type="button" class="quality-trigger" role="combobox" :value="level" :disabled="disabled"
    :title="title" :aria-label="t('Quality')" :aria-expanded="open" :aria-controls="open ? id : undefined"
    :aria-activedescendant="open ? id + '-' + active : undefined"
    @click.stop="open ? close() : show()" @keydown="keydown" @blur="close">
    <span>{{ options[level + 1]?.name }}</span>
  </button>
  <Teleport to="body">
    <div v-if="open" class="quality-layer" @mousedown.prevent @click.self="close" @contextmenu.prevent="close">
      <div :id="id" ref="list" role="listbox" class="quality-list" :aria-label="t('Quality')">
        <div v-for="(option, i) in options" :id="id + '-' + i" :key="option.index" role="option"
          :aria-selected="option.index === level" :class="{ active: active === i }" @click="choose(i)">
          {{ option.name }}
        </div>
      </div>
    </div>
  </Teleport>
</template>
