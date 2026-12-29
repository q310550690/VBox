<!-- 独立插件开发文档窗口（Tauri 单独 WebviewWindow：index.html#/plugin-docs-window） -->
<script setup lang="ts">
import PageScroll from '@/components/PageScroll.vue'
import PluginDocsPanel from '@/views/plugins/PluginDocsPanel.vue'
</script>

<template>
  <div class="plugin-docs-window">
    <PageScroll fill>
      <div class="vbox-page-content">
        <PluginDocsPanel />
      </div>
    </PageScroll>
  </div>
</template>

<style scoped>
.plugin-docs-window {
  height: 100vh;
  box-sizing: border-box;
  overflow: hidden;
  background: var(--content-bg);
  color: var(--text);
}

.plugin-docs-window :deep(.docs-toc-list) {
  max-height: calc(100vh - 260px);
}
</style>
