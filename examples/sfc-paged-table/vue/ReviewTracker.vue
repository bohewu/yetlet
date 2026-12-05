<script setup>
import { ref } from "vue";

defineProps({ count: { type: Number, required: true } });
const reviewed = ref(0);
</script>

<template>
  <div class="review-tracker">
    <p role="status">{{ reviewed }} of {{ count }} reviewed</p>
    <button type="button" :disabled="reviewed >= count" @click="reviewed++">
      Mark one reviewed
    </button>
  </div>
</template>

<style scoped>
.review-tracker { font-variant-numeric: tabular-nums; }
button:disabled { cursor: default; opacity: .65; }
</style>
