/**
 * The WebMCP / agent bridge wrapper. The only file in the app that imports
 * `@ui-sdk/solid/agent`, keeping the "one door" rule (docs/web-ui-sdk.md).
 *
 * Exposes `createAgent`, `registerTools` (which publishes `snapshot`, `query`
 * and `act` through `document.modelContext` when the browser supports WebMCP)
 * and `agentTools` (the three tool schemas).
 */
import {
    agentTools,
    createAgent,
    registerTools,
    type AgentAction,
    type AgentChange,
    type AgentComponent,
    type AgentStep,
    type ObservedChange,
} from '@ui-sdk/solid/agent';

export { agentTools, createAgent, registerTools };
export type { AgentAction, AgentChange, AgentComponent, AgentStep, ObservedChange };

/** Whether the current browser exposes WebMCP's `document.modelContext.registerTool`. */
export function hasWebMcp(): boolean {
    if (typeof document === 'undefined') return false;
    const ctx = (document as Document & { modelContext?: { registerTool?: unknown } }).modelContext;
    return typeof ctx?.registerTool === 'function';
}
