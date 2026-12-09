<script setup lang="ts">
import { useLayoutLeaf } from "@oxleaf/vue";
import { OxleafLink } from "@oxleaf/vue/inertia";
import { computed } from "vue";

const menu = useLayoutLeaf<"menu">("main_menu");

// An item whose link no longer resolves (its page was unpublished or removed) is left out.
const items = computed(() => (menu.value?.fields.items ?? []).filter((item) => item.link !== null));
</script>

<template>
  <nav aria-label="Main menu">
    <ul class="flex flex-wrap gap-4">
      <li v-for="item in items" :key="item._uid">
        <OxleafLink :link="item.link" class="hover:text-rust">{{ item.label }}</OxleafLink>
      </li>
    </ul>
  </nav>
</template>
