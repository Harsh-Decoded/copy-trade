import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { QueryClientProvider } from '@tanstack/react-query'
import { RouterProvider } from '@tanstack/react-router'
import { brand } from './lib/brand'
import { colours } from './lib/colours'
import { queries, startLive, watchUse } from './lib/engine/live'
import { router } from './router'
// The fonts come with the app: Inter for words, Roboto Mono for figures.
import '@fontsource/inter/latin-400.css'
import '@fontsource/inter/latin-ext-400.css'
import '@fontsource/inter/latin-500.css'
import '@fontsource/inter/latin-ext-500.css'
import '@fontsource/inter/latin-600.css'
import '@fontsource/inter/latin-ext-600.css'
import '@fontsource/roboto-mono/latin-400.css'
import '@fontsource/roboto-mono/latin-ext-400.css'
import './globals.css'

colours.init()
const root = createRoot(document.getElementById('root')!)

async function boot() {
  try {
    await startLive()
  } catch {
    // Opened in a plain browser: the engine is reachable only inside the desktop window.
    root.render(<p className="p-6 text-sm">{brand.product} runs as a desktop app: start it with “just run”.</p>)
    return
  }
  watchUse()
  root.render(
    <StrictMode>
      <QueryClientProvider client={queries}>
        <RouterProvider router={router} />
      </QueryClientProvider>
    </StrictMode>,
  )
}

void boot()
