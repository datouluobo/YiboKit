import { useTranslation } from "react-i18next";
import { useState, useEffect } from "react";
import { Palette, Monitor, Laptop, Zap, CheckCircle2, AlertTriangle, AlertCircle, ToggleRight, ToggleLeft, HardDrive, FolderOpen } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { formatOperationError } from "../utils/errorDisplay";

export default function Settings() {
    const { t, i18n } = useTranslation();
    const [currentTheme, setCurrentTheme] = useState("dark");
    const [currentLang, setCurrentLang] = useState(i18n.language || "zh");

    const [isAutostartEnabled, setIsAutostartEnabled] = useState(false);
    const [appVersion, setAppVersion] = useState("");
    const [debugMode, setDebugMode] = useState(false);

    const fetchConfig = () => {
        // Check autostart status
        invoke("plugin:autostart|is_enabled").then((enabled: any) => {
            setIsAutostartEnabled(!!enabled);
        }).catch(e => console.error("Autostart check failed:", e));

        // Get app version
        import("@tauri-apps/api/app").then(({ getVersion }) => {
            getVersion().then(setAppVersion);
        });
    };

    useEffect(() => {
        const theme = localStorage.getItem('yibovibe_theme') || 'dark';
        setCurrentTheme(theme);
        fetchConfig();
    }, []);

    const [alertDialog, setAlertDialog] = useState<{ isOpen: boolean, message: string, type: 'info' | 'error' | 'success' }>({ isOpen: false, message: "", type: 'info' });

    const handleThemeChange = (themeId: string) => {
        setCurrentTheme(themeId);
        localStorage.setItem('yibovibe_theme', themeId);
        document.documentElement.setAttribute('data-theme', themeId);
        // Sync to other windows
        import("@tauri-apps/api/event").then(({ emit }) => {
            emit("theme-changed", themeId);
        });
    };

    const handleLangChange = (langId: string) => {
        setCurrentLang(langId);
        localStorage.setItem('yibovibe_lang', langId);
        i18n.changeLanguage(langId);
    };

    const themes = [
        { id: "dark", name: t('settings.theme_dark_name'), desc: t('settings.theme_dark_desc'), icon: Monitor },
        { id: "linear", name: t('settings.theme_linear_name'), desc: t('settings.theme_linear_desc'), icon: Laptop },
        { id: "macos", name: t('settings.theme_macos_name'), desc: t('settings.theme_macos_desc'), icon: Palette },
        { id: "neon", name: t('settings.theme_neon_name'), desc: t('settings.theme_neon_desc'), icon: Zap },
        { id: "light", name: t('settings.theme_light_name'), desc: t('settings.theme_light_desc'), icon: Monitor }
    ];

    const langs = [
        { id: "zh", name: t('settings.language_chinese') },
        { id: "en", name: t('settings.language_english') }
    ];

    const [cacheStats, setCacheStats] = useState<any>(null);
    const [cacheMaxSize, setCacheMaxSize] = useState(200);
    const cacheUsageRatio = cacheStats?.max_size_mb ? cacheStats.total_size_mb / cacheStats.max_size_mb : 0;
    const cacheOverLimit = Boolean(cacheStats && cacheStats.total_size_mb > cacheStats.max_size_mb);
    const cacheUsageTone = cacheOverLimit ? 'var(--color-danger)' : (cacheUsageRatio >= 0.85 ? 'var(--color-warning)' : 'var(--color-primary)');

    const fetchRuntimeSettings = () => {
        invoke("get_settings").then((settings: any) => {
            setDebugMode(!!settings?.debug_mode);
        }).catch(console.error);
    };

    const fetchCacheStats = () => {
        invoke("get_cache_stats").then((stats: any) => {
            setCacheStats(stats);
            setCacheMaxSize(stats.max_size_mb);
        }).catch(console.error);
    };

    useEffect(() => {
        fetchCacheStats();
        fetchRuntimeSettings();
    }, []);

    const toggleDebugMode = async () => {
        const next = !debugMode;
        try {
            const settings: any = await invoke("get_settings");
            await invoke("update_settings", {
                isSyncEnabled: settings.is_sync_enabled,
                flowhintMinChars: settings.flowhint_min_chars,
                flowhintAcceptTab: settings.flowhint_accept_tab,
                flowhintAcceptRight: settings.flowhint_accept_right,
                debugMode: next,
                imageTransportFormat: settings.image_transport_format || "png",
                flowprobeBackupKeys: !!settings.flowprobe_backup_keys,
            });
            setDebugMode(next);
        } catch (e) {
            setAlertDialog({
                isOpen: true,
                message: formatOperationError(t, "SETTINGS_DEBUG_MODE_FAILED", "settings.error_debug_mode_failed", { detail: String(e) }),
                type: 'error'
            });
        }
    };

    const handleCacheDirChange = async () => {
        try {
            const selected = await open({
                title: t('general.choose'),
                directory: true,
                multiple: false,
            });
            if (selected && typeof selected === "string") {
                await invoke("set_cache_dir", { path: selected });
                fetchCacheStats();
                setAlertDialog({ isOpen: true, message: t('general.moved'), type: 'success' });
            }
        } catch (e) {
            setAlertDialog({
                isOpen: true,
                message: formatOperationError(t, "SETTINGS_CACHE_DIR_CHANGE_FAILED", "settings.error_cache_dir_change_failed", { detail: String(e) }),
                type: 'error'
            });
        }
    };

    const handleCacheMaxSizeChange = async (mb: number) => {
        try {
            await invoke("set_cache_max_size", { mb });
            setCacheMaxSize(mb);
            fetchCacheStats();
        } catch (e) {
            setAlertDialog({
                isOpen: true,
                message: formatOperationError(t, "SETTINGS_CACHE_MAX_SIZE_FAILED", "settings.error_cache_max_size_failed", { detail: String(e) }),
                type: 'error'
            });
        }
    };

    const toggleAutostart = async () => {
        try {
            if (isAutostartEnabled) {
                await invoke("plugin:autostart|disable");
            } else {
                await invoke("plugin:autostart|enable");
            }
            setIsAutostartEnabled(!isAutostartEnabled);
        } catch (e) {
            setAlertDialog({
                isOpen: true,
                message: formatOperationError(t, "SETTINGS_AUTOSTART_FAILED", "settings.error_autostart_failed", { detail: String(e) }),
                type: 'error'
            });
        }
    };

    return (
        <div style={{ width: '100%', flex: 1, minHeight: 0, overflowY: 'auto', padding: '0 6px 12px 0', overflowWrap: 'anywhere' }}>
            <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', marginBottom: '16px' }}>
                <div>
                    <h1 style={{ fontSize: '22px', fontWeight: 700, display: 'flex', alignItems: 'center', gap: '10px', margin: 0 }}>
                        <Palette size={22} color="var(--color-primary)" />
                        {t('settings.title')}
                    </h1>
                    <p style={{ color: 'var(--color-text-muted)', fontSize: '13px', marginTop: '6px' }}>{t('settings.subtitle')}</p>
                </div>
                {appVersion && (
                    <div style={{ 
                        marginTop: '10px',
                        padding: '4px 12px', 
                        borderRadius: '100px', 
                        background: 'var(--color-surface-elevated)', 
                        border: '1px solid var(--color-glass-border)',
                        color: 'var(--color-text-dim)', 
                        fontSize: '12px', 
                        fontWeight: 600,
                        letterSpacing: '0.5px',
                        boxShadow: 'var(--shadow-glass)'
                    }}>
                        RELEASE v{appVersion}
                    </div>
                )}
            </div>

            {/* Language & Autostart */}
            <div className="glass-panel" style={{ padding: '11px 14px', borderRadius: 'var(--radius-lg)', marginBottom: '10px' }}>
                <div style={{ display: 'flex', justifyContent: 'flex-end', alignItems: 'center' }}>
                    <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: '12px' }}>
                        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
                            {langs.map((lang) => {
                                const isActive = currentLang === lang.id;
                                return (
                                    <button
                                        key={lang.id}
                                        onClick={() => handleLangChange(lang.id)}
                                        style={{
                                            border: isActive ? '1px solid var(--color-primary)' : '1px solid var(--color-border)',
                                            background: isActive ? 'var(--color-primary-glow)' : 'var(--color-surface-elevated)',
                                            color: isActive ? 'var(--color-primary)' : 'var(--color-text-main)',
                                            padding: '8px 20px',
                                            borderRadius: '100px',
                                            cursor: 'pointer',
                                            fontWeight: 600,
                                            fontSize: '13px',
                                            transition: 'all 0.2s',
                                            display: 'flex',
                                            alignItems: 'center',
                                            gap: '6px'
                                        }}
                                    >
                                        {isActive && <CheckCircle2 size={14} />}
                                        {lang.name}
                                    </button>
                                );
                            })}
                        </div>

                        <div style={{ width: '1px', height: '32px', background: 'var(--color-border)' }} />

                        <button 
                            onClick={toggleAutostart}
                            style={{
                                background: isAutostartEnabled ? 'rgba(34, 197, 94, 0.15)' : 'var(--color-surface-elevated)',
                                border: `1px solid ${isAutostartEnabled ? 'rgba(34, 197, 94, 0.3)' : 'var(--color-border)'}`,
                                color: isAutostartEnabled ? '#22c55e' : 'var(--color-text-muted)',
                                padding: '8px 18px',
                                borderRadius: '100px',
                                display: 'flex',
                                alignItems: 'center',
                                gap: '8px',
                                cursor: 'pointer',
                                fontWeight: 600,
                                fontSize: '13px',
                                transition: 'all 0.2s'
                            }}
                        >
                            {isAutostartEnabled ? <ToggleRight size={20} /> : <ToggleLeft size={20} />}
                            {isAutostartEnabled ? t('general.startOn') : t('general.startOff')}
                        </button>
                    </div>
                </div>
            </div>

            <div className="glass-panel" style={{ padding: '11px 14px', borderRadius: 'var(--radius-lg)', marginBottom: '10px' }}>
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: '10px', flexWrap: 'wrap' }}>
                    <div>
                        <div style={{ fontSize: '15px', fontWeight: 700, color: 'var(--color-text-main)' }}>
                            {t('settings.debug_mode_title')}
                        </div>
                        <div style={{ fontSize: '12px', color: 'var(--color-text-muted)', marginTop: '6px', lineHeight: 1.6, maxWidth: '680px' }}>
                            {t('settings.debug_mode_desc')}
                        </div>
                    </div>
                    <button
                        onClick={toggleDebugMode}
                        style={{
                            background: debugMode ? 'rgba(245, 158, 11, 0.14)' : 'var(--color-surface-elevated)',
                            border: `1px solid ${debugMode ? 'rgba(245, 158, 11, 0.35)' : 'var(--color-border)'}`,
                            color: debugMode ? '#f59e0b' : 'var(--color-text-muted)',
                            padding: '9px 18px',
                            borderRadius: '100px',
                            display: 'inline-flex',
                            alignItems: 'center',
                            gap: '8px',
                            cursor: 'pointer',
                            fontWeight: 600,
                            fontSize: '13px',
                            transition: 'all 0.2s'
                        }}
                    >
                        {debugMode ? <ToggleRight size={20} /> : <ToggleLeft size={20} />}
                        {debugMode ? t('settings.debug_mode_on') : t('settings.debug_mode_off')}
                    </button>
                </div>
            </div>

            {/* Clipboard History Cache */}
            <div className="glass-panel" style={{ padding: '11px 14px', borderRadius: 'var(--radius-lg)', marginBottom: '10px' }}>
                <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: '16px', marginBottom: '12px', flexWrap: 'wrap' }}>
                    <div style={{ display: 'flex', alignItems: 'center', gap: '10px' }}>
                        <HardDrive size={16} color="var(--color-primary)" />
                        <div>
                            <div style={{ fontSize: '14px', fontWeight: 600 }}>{t('general.cache')}</div>
                            <div style={{ fontSize: '11px', color: 'var(--color-text-dim)', marginTop: '4px' }}>
                                {t('general.desc')}
                            </div>
                        </div>
                    </div>
                </div>
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 234px), 1fr))', gap: '16px', alignItems: 'stretch' }}>
                    <div style={{
                        display: 'flex',
                        flexDirection: 'column',
                        gap: '8px',
                        padding: '11px 14px',
                        borderRadius: '14px',
                        background: 'var(--color-surface-elevated)',
                        border: '1px solid var(--color-glass-border)',
                        minWidth: 0,
                        minHeight: '138px'
                    }}>
                        <div style={{ fontSize: '12px', fontWeight: 600, color: 'var(--color-text-main)' }}>{t('general.dir')}</div>
                        <div style={{ display: 'flex', alignItems: 'center', gap: '8px', minWidth: 0 }}>
                            <FolderOpen size={14} color="var(--color-text-muted)" />
                            <span style={{ fontSize: '12px', color: 'var(--color-text-muted)', overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' as const }}>
                                {cacheStats?.cache_dir || '...'}
                            </span>
                        </div>
                        <div style={{ fontSize: '11px', color: 'var(--color-text-dim)', lineHeight: 1.5 }}>
                            {t('general.moveDesc')}
                        </div>
                        <div style={{ marginTop: 'auto', display: 'flex', justifyContent: 'flex-end' }}>
                            <button
                                onClick={handleCacheDirChange}
                                className="btn-ghost"
                                style={{ padding: '6px 12px', fontSize: '11px', border: '1px solid var(--color-border)', borderRadius: '8px' }}
                            >
                                {t('general.change')}
                            </button>
                        </div>
                    </div>
                    <div style={{
                        display: 'flex',
                        flexDirection: 'column',
                        gap: '8px',
                        padding: '11px 14px',
                        borderRadius: '14px',
                        background: 'var(--color-surface-elevated)',
                        border: '1px solid var(--color-glass-border)',
                        minWidth: 0,
                        minHeight: '138px'
                    }}>
                        <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'flex-start', gap: '12px', flexWrap: 'wrap' }}>
                            <div>
                                <div style={{ fontSize: '12px', fontWeight: 600, color: 'var(--color-text-main)' }}>{t('general.limit')}</div>
                                <div style={{ fontSize: '11px', color: 'var(--color-text-dim)', marginTop: '4px', lineHeight: 1.5 }}>
                                    {t('general.limitDesc')}
                                </div>
                            </div>
                            {cacheStats && (
                                <div style={{ textAlign: 'right' }}>
                                    <div style={{ fontSize: '12px', fontWeight: 600, color: cacheUsageTone }}>
                                        {t('general.entries', { count: cacheStats.total_entries })} · {cacheStats.total_size_mb} MB / {cacheStats.max_size_mb} MB
                                    </div>
                                    {cacheOverLimit && (
                                        <div style={{ fontSize: '11px', color: 'var(--color-danger)', marginTop: '4px' }}>
                                            {t('general.over')}
                                        </div>
                                    )}
                                </div>
                            )}
                        </div>
                        <div style={{
                            width: '100%',
                            height: '8px',
                            borderRadius: '999px',
                            background: 'var(--color-bg-base)',
                            overflow: 'hidden'
                        }}>
                            <div style={{
                                width: `${Math.min(cacheUsageRatio * 100, 100)}%`,
                                height: '100%',
                                borderRadius: '999px',
                                background: cacheUsageTone,
                                transition: 'width 0.2s ease'
                            }} />
                        </div>
                        <div style={{ display: 'flex', flexWrap: 'wrap', gap: '8px' }}>
                            {[100, 200, 500, 1000].map(mb => (
                                <button
                                    key={mb}
                                    onClick={() => handleCacheMaxSizeChange(mb)}
                                    style={{
                                        padding: '5px 12px',
                                        borderRadius: '999px',
                                        fontSize: '11px',
                                        fontWeight: cacheMaxSize === mb ? 600 : 500,
                                        background: cacheMaxSize === mb ? 'var(--color-primary-glow)' : 'transparent',
                                        color: cacheMaxSize === mb ? 'var(--color-primary)' : 'var(--color-text-muted)',
                                        border: cacheMaxSize === mb ? '1px solid var(--color-primary)' : '1px solid var(--color-border)',
                                        cursor: 'pointer',
                                        transition: 'all 0.15s',
                                    }}
                                >
                                    {mb >= 1000 ? `${mb / 1000}G` : `${mb}M`}
                                </button>
                            ))}
                        </div>
                        <div style={{ fontSize: '11px', color: 'var(--color-text-dim)', lineHeight: 1.5, marginTop: 'auto' }}>
                            {t('general.check')}
                        </div>
                    </div>
                </div>
            </div>

            {/* Theme Selector */}
            <div className="glass-panel" style={{ padding: '12px', borderRadius: 'var(--radius-lg)' }}>
                <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(min(100%, 234px), 1fr))', gap: '10px' }}>
                    {themes.map((theme) => {
                        const isActive = currentTheme === theme.id;
                        return (
                            <div
                                key={theme.id}
                                onClick={() => handleThemeChange(theme.id)}
                                style={{
                                    border: isActive ? '1px solid var(--color-primary)' : '1px solid var(--color-border)',
                                    background: isActive ? 'var(--color-primary-glow)' : 'var(--color-surface-elevated)',
                                    padding: '12px',
                                    borderRadius: 'var(--radius-md)',
                                    cursor: 'pointer',
                                    display: 'flex',
                                    alignItems: 'flex-start',
                                    gap: '12px',
                                    transition: 'all 0.2s',
                                    position: 'relative'
                                }}
                            >
                                <div style={{
                                    padding: '10px',
                                    borderRadius: '50%',
                                    background: isActive ? 'var(--color-primary)' : 'var(--color-border)',
                                    color: isActive ? '#fff' : 'var(--color-text-muted)'
                                }}>
                                    <theme.icon size={20} />
                                </div>
                                <div>
                                    <h4 style={{ margin: '0 18px 4px 0', fontSize: '15px', color: isActive ? 'var(--color-primary)' : 'var(--color-text-main)' }}>
                                        {theme.name}
                                    </h4>
                                    <p style={{ margin: 0, fontSize: '12px', color: 'var(--color-text-muted)', lineHeight: 1.4 }}>
                                        {theme.desc}
                                    </p>
                                </div>
                                {isActive && (
                                    <div style={{ position: 'absolute', top: '10px', right: '10px', color: 'var(--color-primary)' }}>
                                        <CheckCircle2 size={18} />
                                    </div>
                                )}
                            </div>
                        );
                    })}
                </div>
            </div>

            {/* Custom Alert Dialog */}
            {
                alertDialog.isOpen && (
                    <div style={{
                        position: 'fixed', top: 0, left: 0, right: 0, bottom: 0,
                        background: 'rgba(0,0,0,0.4)', backdropFilter: 'blur(3px)',
                        display: 'flex', alignItems: 'center', justifyContent: 'center',
                        zIndex: 1000,
                        animation: 'fadeIn 0.2s ease-out'
                    }}>
                        <div className="glass-panel" style={{
                            width: '360px',
                            background: 'var(--color-bg-base)',
                            padding: '24px',
                            boxShadow: '0 8px 32px rgba(0,0,0,0.5)',
                            display: 'flex', flexDirection: 'column', gap: '20px',
                        }}>
                            <div style={{ display: 'flex', alignItems: 'center', gap: '12px' }}>
                                <div style={{
                                    padding: '10px',
                                    background: alertDialog.type === 'error' ? 'rgba(239,68,68,0.1)'
                                        : (alertDialog.type === 'success' ? 'rgba(34,197,94,0.1)' : 'rgba(239,160,0,0.1)'),
                                    borderRadius: '100px',
                                    color: alertDialog.type === 'error' ? '#ef4444'
                                        : (alertDialog.type === 'success' ? '#22c55e' : '#f59e0b')
                                }}>
                                    {alertDialog.type === 'error' ? <AlertTriangle size={24} /> :
                                        (alertDialog.type === 'success' ? <CheckCircle2 size={24} /> : <AlertCircle size={24} />)}
                                </div>
                                <div>
                                    <h3 style={{ margin: 0, fontSize: '16px', fontWeight: 600 }}>{t('general.notice')}</h3>
                                    <p style={{ margin: '4px 0 0 0', fontSize: '13px', color: 'var(--color-text-muted)', lineHeight: 1.4 }}>{alertDialog.message}</p>
                                </div>
                            </div>
                            <div style={{ display: 'flex', justifyContent: 'flex-end', gap: '12px' }}>
                                <button onClick={() => setAlertDialog({ ...alertDialog, isOpen: false })} className="btn-primary" style={{ padding: '8px 20px', fontSize: '14px', borderRadius: 'var(--radius-md)' }}>{t('general.ok')}</button>
                            </div>
                        </div>
                    </div>
                )
            }

        </div >
    );
}
