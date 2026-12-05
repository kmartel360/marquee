import { createPinia } from 'pinia'
import { createApp } from 'vue'
import { installGlobalErrorLogging } from '@/lib/logger'
import { useAppearanceStore } from '@/stores/appearance'
import App from './App.vue'
import router from './router'
import './assets/index.css'

const app = createApp(App)
const pinia = createPinia()
installGlobalErrorLogging(app)
app.use(pinia)
useAppearanceStore(pinia).init()
app.use(router)
app.mount('#app')
