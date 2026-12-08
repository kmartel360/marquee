import { createPinia } from 'pinia'
import { createApp } from 'vue'
import { i18n } from '@/i18n'
import { installGlobalErrorLogging } from '@/lib/logger'
import { useAppearanceStore } from '@/stores/appearance'
import { useLocaleStore } from '@/stores/locale'
import App from './App.vue'
import router from './router'
import './assets/index.css'

const app = createApp(App)
const pinia = createPinia()
installGlobalErrorLogging(app)
app.use(pinia)
app.use(i18n)
useAppearanceStore(pinia).init()
useLocaleStore(pinia).init()
app.use(router)
app.mount('#app')
