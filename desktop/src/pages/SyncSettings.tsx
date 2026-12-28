import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useOutletContext } from 'react-router-dom';
import { invoke } from '@tauri-apps/api/core';
import { open, save } from '@tauri-apps/plugin-dialog';
import { Archive, Cloud, RefreshCw } from 'lucide-react';
import type { SessionContext } from '../components/Layout';
import Login, { addressError, type NasSession } from './Login';
import './SyncSettings.css';

interface Settings {
    is_sync_enabled: boolean;
    flowhint_min_chars: number;
    flowhint_accept_tab: boolean;
    flowhint_accept_right: boolean;
    debug_mode: boolean;
    image_transport_format: string;
    flowprobe_backup_keys: boolean;
}
interface Preferences { auto_sync_text: boolean; auto_sync_image: boolean }

export default function SyncSettings() {
    const { t } = useTranslation();
    const { session, pending } = useOutletContext<SessionContext>();
    const [settings, setSettings] = useState<Settings>();
    const [prefs, setPrefs] = useState<Preferences>();
    const [fingerprint, setFingerprint] = useState('');
    const [busy, setBusy] = useState(false);
    const [notice, setNotice] = useState('');
    const [error, setError] = useState('');
    const [confirm, setConfirm] = useState<{ text: string; run: () => Promise<void> }>();
    const online = session?.authenticated && session.connected;

    useEffect(() => {
        invoke<Settings>('get_settings').then(setSettings).catch(() => setError(t('nas.readFailed')));
        invoke<Preferences>('get_flowsync_auto_sync_prefs').then(setPrefs).catch(() => setError(t('nas.readFailed')));
    }, [t]);

    useEffect(() => {
        if (settings?.debug_mode) invoke<{ device_fingerprint: string }>('get_app_config')
            .then(config => setFingerprint(config.device_fingerprint)).catch(() => setFingerprint(''));
    }, [settings?.debug_mode]);

    async function perform(run: () => Promise<void>) {
        setBusy(true);
        setNotice('');
        setError('');
        try { await run(); }
        catch (e) { setError(t('nas.failed', { detail: String(e) })); }
        finally { setBusy(false); }
    }

    function change(patch: Partial<Settings>) {
        void perform(async () => {
            const next = { ...await invoke<Settings>('get_settings'), ...patch };
            await invoke('update_settings', {
                isSyncEnabled: next.is_sync_enabled,
                flowhintMinChars: next.flowhint_min_chars,
                flowhintAcceptTab: next.flowhint_accept_tab,
                flowhintAcceptRight: next.flowhint_accept_right,
                debugMode: next.debug_mode,
                imageTransportFormat: next.image_transport_format,
                flowprobeBackupKeys: next.flowprobe_backup_keys,
            });
            setSettings(next);
        });
    }

    function toggle(key: keyof Preferences) {
        if (!prefs) return;
        void perform(async () => {
            const next = { ...prefs, [key]: !prefs[key] };
            await invoke('set_flowsync_auto_sync_prefs', { autoSyncText: next.auto_sync_text, autoSyncImage: next.auto_sync_image });
            setPrefs(next);
        });
    }

    const filters = [{ name: t('settings.backup_filter'), extensions: ['yvb'] }];
    async function exportBackup() {
        const destPath = await save({ title: t('settings.export_title'), filters });
        if (!destPath) return;
        await invoke('export_config', { destPath });
        setNotice(t('nas.exported'));
    }

    async function importBackup() {
        const srcPath = await open({ title: t('settings.import_title'), multiple: false, filters });
        if (!srcPath) return;
        setConfirm({ text: t('nas.replace'), run: async () => {
            await invoke('import_config', { srcPath });
            window.location.reload();
        } });
    }

    function overwrite(action: 'push_local' | 'pull_remote') {
        if (!online) return;
        const { username, server_url: serverUrl } = session;
        setConfirm({ text: t(action === 'push_local' ? 'nas.pushConfirm' : 'nas.pullConfirm'), run: async () => {
            const current = await invoke<NasSession>('get_nas_session');
            if (!current.authenticated || !current.connected || current.server_url !== serverUrl || current.username !== username ||
                addressError(serverUrl) || !await invoke<boolean>('has_saved_credential', { serverUrl, username })) {
                throw new Error(t('settings.error_remote_account_required'));
            }
            if (!await invoke<boolean>('resolve_sync_conflict', { action, serverUrl, username })) throw new Error(t('nas.maintenance'));
            if (action === 'pull_remote') window.location.reload();
            else setNotice(t('nas.pushed'));
        } });
    }

    return <div className="nas-page">
        <header><h1><Cloud size={22} />{t('nas.title')}</h1><p>{t('nas.subtitle')}</p></header>
        <Login />
        <fieldset className="nas-grid" disabled={busy || !!confirm}>
            <section className="glass-panel">
                <h2><RefreshCw size={16} />{t('nas.sync')}</h2>
                <label><input type="checkbox" checked={!!settings?.is_sync_enabled} disabled={!settings} onChange={e => change({ is_sync_enabled: e.target.checked })} />{t('nas.enable')}</label>
                <p>{t(!settings ? 'nas.unknown' : !settings.is_sync_enabled ? 'nas.paused' : online ? 'nas.ready' : 'nas.waiting')}</p>
                <div className="nas-options">
                    <label><input type="checkbox" disabled={!prefs} checked={!!prefs?.auto_sync_text} onChange={() => toggle('auto_sync_text')} />{t('nas.text')}</label>
                    <label><input type="checkbox" disabled={!prefs} checked={!!prefs?.auto_sync_image} onChange={() => toggle('auto_sync_image')} />{t('nas.image')}</label>
                </div>
                <label className="nas-row">{t('nas.format')}
                    <select className="modern-input" disabled={!settings} value={settings?.image_transport_format || 'png'} onChange={e => change({ image_transport_format: e.target.value })}>
                        <option value="png">PNG · {t('nas.lossless')}</option>
                        <option value="webp_lossless">WebP · {t('nas.lossless')}</option>
                        <option value="jpeg">JPEG · {t('nas.lossy')}</option>
                    </select>
                </label>
            </section>
            <section className="glass-panel">
                <h2><Archive size={16} />{t('settings.backup_title')}</h2>
                <p>{t('nas.local')}</p>
                <label><input type="checkbox" checked={!!settings?.flowprobe_backup_keys} disabled={!settings} onChange={e => change({ flowprobe_backup_keys: e.target.checked })} />{t('settings.flowprobe_backup_title')}</label>
                <p>{t('settings.flowprobe_backup_desc')}</p>
                <div className="nas-options">
                    <button className="btn-primary" onClick={() => perform(exportBackup)}>{t('settings.btn_export')}</button>
                    <button className="btn-ghost" onClick={() => perform(importBackup)}>{t('settings.btn_import')}</button>
                </div>
            </section>
            {settings?.debug_mode && <section className="glass-panel nas-debug">
                <h2>{t('nas.maintenance')}</h2>
                <p>{t('settings.error_remote_account_required')}</p>
                <div className="nas-options">
                    <button className="btn-ghost" disabled={!online || pending} onClick={() => overwrite('push_local')}>{t('nas.push')}</button>
                    <button className="btn-ghost" disabled={!online || pending} onClick={() => overwrite('pull_remote')}>{t('nas.pull')}</button>
                </div>
                <p>{t('nas.fingerprint')}: {fingerprint || '—'}</p>
                <button className="btn-ghost" onClick={() => setConfirm({ text: t('nas.resetConfirm'), run: async () => {
                    setFingerprint(await invoke<string>('regenerate_device_fingerprint'));
                    setNotice(t('nas.restart'));
                } })}>{t('nas.reset')}</button>
            </section>}
        </fieldset>
        {confirm && <div className="nas-feedback glass-panel" role="alertdialog" aria-label={confirm.text}>
            <strong>{confirm.text}</strong>
            <div className="nas-options">
                <button className="btn-ghost" onClick={() => setConfirm(undefined)}>{t('nas.cancel')}</button>
                <button className="btn-primary" onClick={() => { setConfirm(undefined); void perform(confirm.run); }}>{t('nas.confirm')}</button>
            </div>
        </div>}
        {(error || notice || busy) && <div className="nas-feedback" role={error ? 'alert' : 'status'}>{error || notice || t('nas.busy')}</div>}
    </div>;
}
