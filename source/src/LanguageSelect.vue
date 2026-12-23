<script setup lang="ts">
import ChoiceSelect from './ChoiceSelect.vue'
import { locale, locales, setLocale, t } from './i18n'

defineProps<{ disabled:boolean }>()
const options = locales.map(item => ({ value:item.tag, label:item.name, lang:item.html }))
function choose(value:string) {
  const item = locales.find(item => item.tag === value)
  if (item) setLocale(item.tag)
}
</script>

<template>
  <ChoiceSelect class="language-trigger" :label="t('Display language')" :disabled="disabled" :options="options" :value="locale" @choose="choose"/>
</template>
