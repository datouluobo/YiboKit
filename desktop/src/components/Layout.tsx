import { Navigate, Outlet, useOutletContext, useNavigate, useLocation } from "react-router-dom";
import { useTranslation } from "react-i18next";
import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
    LayoutDashboard, Flame, ShieldCheck, Settings, Cloud, BookOpen, Keyboard, Shield, Database,
    Sparkles
} from "lucide-react";

import { publishSession, startNas, type NasSession } from "../pages/Login";

export interface SessionContext {
    session: NasSession | null;
    pending: boolean;
    setPending: (value: boolean) => void;
    autoFailed: boolean;
}

function canManage(session: NasSession | null) {
    return !!session?.authenticated && session.connected && session.role === 'admin';
}

export function AdminOnly({ children }: { children: React.ReactNode }) {
    const { session, pending } = useOutletContext<SessionContext>();
    if (pending) return null;
    return canManage(session) ? children : <Navigate to="/app/flowmind" replace />;
}

interface NavItem {
    id: string;
    path: string;
    icon: any;
    labelKey: string;
    tooltipKey: string;
    disabled?: boolean;
    group?: string;
}

const BASE_NAV: NavItem[] = [
    // Group 1: Input
    { id: "flowmind", path: "/app/flowmind", icon: Sparkles, labelKey: "nav.flowmind", tooltipKey: "nav.tooltip_flowmind" },

    // Group 2: Capability Layer
    { id: "flowprobe", path: "/app/flowprobe", icon: Database, labelKey: "nav.flowprobe", tooltipKey: "nav.tooltip_flowprobe" },
    { id: "flowsync", path: "/app/flowsync", icon: Flame, labelKey: "nav.flowsync", tooltipKey: "nav.tooltip_flowsync" },
    { id: "flowkeys", path: "/app/flowkeys", icon: Keyboard, labelKey: "nav.flowkeys", tooltipKey: "nav.tooltip_flowkeys" },
    { id: "flowrules", path: "/app/flowrules", icon: ShieldCheck, labelKey: "nav.flowrules", tooltipKey: "nav.tooltip_flowrules" },

    // Group 3: System
    { id: "sync-settings", path: "/app/sync-settings", icon: Cloud, labelKey: "nas.title", tooltipKey: "nas.subtitle" },
    { id: "settings", path: "/app/settings", icon: Settings, labelKey: "nav.settings", tooltipKey: "nav.tooltip_settings" },
];

const ADMIN_ITEM: NavItem = {
    id: "admin", path: "/app/admin", icon: Shield, labelKey: "nav.admin", tooltipKey: "nav.tooltip_admin"
};

const FLOWINFO_ITEM: NavItem = {
    id: "flowinfo", path: "/app/flowinfo", icon: BookOpen, labelKey: "nav.flowinfo", tooltipKey: "nav.tooltip_flowinfo"
};

export default function Layout() {
    const { t } = useTranslation();
    const navigate = useNavigate();
    const location = useLocation();
    const [session, setSession] = useState<NasSession | null>(null);
    const [pending, setPending] = useState(true);
    const [autoFailed, setAutoFailed] = useState(false);
    const isAdmin = !pending && canManage(session);

    useEffect(() => {
        let revision = 0;
        let mounted = true;
        const refresh = async () => {
            const request = ++revision;
            const current = await invoke<NasSession>("get_nas_session").catch(() => null);
            if (!mounted || request !== revision) return;
            publishSession(current);
            setSession(current);
        };
        const changed = () => {
            setSession(null);
            setAutoFailed(false);
            void refresh();
        };
        window.addEventListener('yibokit-session-changed', changed);
        window.addEventListener('focus', refresh);
        const timer = window.setInterval(refresh, 5000);
        startNas().then(failed => {
            if (!mounted) return;
            setAutoFailed(failed);
            void refresh().finally(() => { if (mounted) setPending(false); });
        });
        return () => {
            mounted = false;
            window.clearInterval(timer);
            window.removeEventListener('focus', refresh);
            window.removeEventListener('yibokit-session-changed', changed);
        };
    }, []);

    const navItems = useMemo(() => {
        if (!isAdmin) return [...BASE_NAV, FLOWINFO_ITEM];
        return [...BASE_NAV, ADMIN_ITEM, FLOWINFO_ITEM];
    }, [isAdmin]);

    return (
        <div className="layout-container" style={{ display: 'flex', height: '100%', width: '100%', overflow: 'hidden' }}>
            <aside className="glass-panel sidebar" style={{
                display: 'flex', flexDirection: 'column', padding: '20px 0',
                borderRight: '1px solid var(--color-glass-border)',
                background: 'var(--color-surface-elevated)',
                minWidth: '220px', maxWidth: '220px'
            }}>
                {/* Logo */}
                <div style={{
                    padding: '0 20px', marginBottom: '20px', fontWeight: 700, fontSize: '17px',
                    display: 'flex', alignItems: 'center', gap: '10px',
                    letterSpacing: '0.5px'
                }}>
                    <LayoutDashboard size={20} color="var(--color-primary)" />
                    {t('product_name')}
                </div>

                {/* Nav Items */}
                <div style={{ flex: 1, display: 'flex', flexDirection: 'column', gap: '2px', padding: '0 12px', overflowY: 'auto' }}>
                    {navItems.map((item) => {
                        const isActive = location.pathname === item.path;
                        const showDivider = item.id === 'sync-settings';
                        return (
                            <div key={item.id}>
                                {showDivider && <div style={{ height: '1px', background: 'var(--color-border)', margin: '8px 14px', opacity: 0.5 }} />}
                                <div
                                    title={t(item.tooltipKey)}
                                    style={{
                                        padding: '8px 14px',
                                        borderRadius: 'var(--radius-md)',
                                        cursor: item.disabled ? 'not-allowed' : 'pointer',
                                        display: 'flex',
                                        alignItems: 'center',
                                        gap: '11px',
                                        fontSize: '13.5px',
                                        opacity: item.disabled ? 0.45 : 1,
                                        background: isActive ? 'var(--color-primary-glow)' : 'transparent',
                                        color: isActive ? 'var(--color-primary)' : 'var(--color-text-main)',
                                        transition: 'background 0.2s, color 0.15s',
                                    }}
                                    onClick={() => {
                                        if (!item.disabled) navigate(item.path);
                                    }}
                                    onMouseEnter={(e) => {
                                        if (!item.disabled && !isActive) {
                                            e.currentTarget.style.background = 'var(--color-glass-bg)';
                                        }
                                    }}
                                    onMouseLeave={(e) => {
                                        if (!item.disabled && !isActive) {
                                            e.currentTarget.style.background = 'transparent';
                                        }
                                    }}
                                >
                                    <item.icon size={17} />
                                    <span style={{ flex: 1 }}>{t(item.labelKey)}</span>
                                    {item.disabled && (
                                        <span style={{
                                            fontSize: '9px', fontWeight: 600,
                                            background: 'var(--color-border)',
                                            padding: '2px 6px', borderRadius: '4px',
                                            letterSpacing: '0.5px', textTransform: 'uppercase'
                                        }}>
                                            WIP
                                        </span>
                                    )}
                                </div>
                            </div>
                        );
                    })}
                </div>
            </aside>
            <main style={{ flex: 1, minWidth: 0, padding: '24px', display: 'flex', flexDirection: 'column', minHeight: 0 }}>
                <Outlet context={{ session, pending, setPending, autoFailed } satisfies SessionContext} />
            </main>
        </div>
    );
}
