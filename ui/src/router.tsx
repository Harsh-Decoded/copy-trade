// The path names the page inside the frame. An unknown path opens the Dashboard.
import { createRootRoute, createRoute, createRouter, Outlet } from '@tanstack/react-router'
import { Toaster } from '@/components/ui/toast'
import { TooltipProvider } from '@/components/ui/tooltip'
import { AccountsPage } from './pages/accounts/AccountsPage'
import { DashboardPage } from './pages/dashboard/DashboardPage'
import { InstrumentsPage } from './pages/instruments/InstrumentsPage'
import { LogsPage } from './pages/logs/LogsPage'
import { MarketDataPage } from './pages/market-data/MarketDataPage'
import { MasterPage } from './pages/master/MasterPage'
import { UsersPage } from './pages/users/UsersPage'
import { AppGate } from './shell/AppGate'

const rootRoute = createRootRoute({
  component: () => (
    <Toaster>
      <TooltipProvider delay={300}>
        <AppGate>
          <Outlet />
        </AppGate>
      </TooltipProvider>
    </Toaster>
  ),
  notFoundComponent: DashboardPage,
})

const routeTree = rootRoute.addChildren([
  createRoute({ getParentRoute: () => rootRoute, path: '/', component: DashboardPage }),
  createRoute({ getParentRoute: () => rootRoute, path: '/logs', component: LogsPage }),
  createRoute({ getParentRoute: () => rootRoute, path: '/accounts', component: AccountsPage }),
  createRoute({ getParentRoute: () => rootRoute, path: '/market-data', component: MarketDataPage }),
  createRoute({ getParentRoute: () => rootRoute, path: '/instruments', component: InstrumentsPage }),
  createRoute({ getParentRoute: () => rootRoute, path: '/master', component: MasterPage }),
  createRoute({ getParentRoute: () => rootRoute, path: '/users', component: UsersPage }),
])

export const router = createRouter({ routeTree, defaultPreload: false })

declare module '@tanstack/react-router' {
  interface Register {
    router: typeof router
  }
}
