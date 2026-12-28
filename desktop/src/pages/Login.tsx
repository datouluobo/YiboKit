import { useEffect, useState, type FormEvent } from 'react';
import { useOutletContext } from 'react-router-dom';
import { invoke } from '@tauri-apps/api/core';
import { useTranslation } from 'react-i18next';
import type { SessionContext } from '../components/Layout';
import { resolveAuthError } from '../utils/errorDisplay';

export interface NasSession {
    authenticated: boolean;
    connected: boolean;
    role: string;
    username: string;
    server_url: string;
}

const read = (key: string) => localStorage.getItem(`yibovibe_${key}`) || '';
const store = (key: string, value: string) => {
    if (value) localStorage.setItem(`yibovibe_${key}`, value);
    else localStorage.removeItem(`yibovibe_${key}`);
};
const clean = (url: string) => url.trim().replace(/\/+$/, '');
// Legacy consumers may reconnect using these two keys. Expose only a live
// account here, never the last sign-in form or a failed startup attempt.
export function publishSession(session: NasSession | null) {
    const active = session?.authenticated && !addressError(session.server_url);
    store('server_url', active ? session.server_url : '');
    store('username', active ? session.username : '');
}

const notify = () => window.dispatchEvent(new Event('yibokit-session-changed'));

// Never upgrade and replay a credential against a different origin. Only
// literal private addresses, loopback and mDNS can opt into LAN HTTP.
export function addressError(value: string) {
    if (!/^https?:\/\//i.test(value) || /[\s\\|?#]/.test(value)) return 'nas.invalid';
    try {
        const url = new URL(value);
        if (url.username || url.password) return 'nas.invalid';
        if (url.protocol === 'https:') return '';
        const host = url.hostname;
        if (host === 'localhost' || host.endsWith('.local') || host === '[::1]' || /^\[(?:f[cd][\da-f]{2}|fe[89ab][\da-f]):/.test(host)) return '';
        if (/^\d+\.\d+\.\d+\.\d+$/.test(host) && /^(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|169\.254\.)/.test(host)) return '';
        return 'nas.https';
    } catch {
        return 'nas.invalid';
    }
}

function historyUrls() {
    try {
        const list: unknown = JSON.parse(read('server_url_history'));
        if (Array.isArray(list)) return list.filter((v): v is string => typeof v === 'string' && !addressError(v)).map(clean);
    } catch { /* Ignore corrupt history. */ }
    return [];
}

let startup: Promise<boolean> | undefined;
export function startNas() {
    return startup ??= restore().catch(() => true);
}

async function restore() {
    const serverUrl = clean(read('nas_url') || read('server_url'));
    const username = read('nas_url') ? read('nas_user') : read('username').trim();
    publishSession(null);
    const auto = read('auto_login') === 'true';
    store('server_url_history', JSON.stringify([...new Set(historyUrls())].slice(0, 5)));
    store('user_role', '');
    if (addressError(serverUrl) || !username) {
        store('nas_url', '');
        store('nas_user', '');
        store('auto_login', '');
        store('saved_pwd', '');
        return auto;
    }
    store('nas_url', serverUrl);
    store('nas_user', username);
    const identity = { serverUrl, username };
    const legacy = read('saved_pwd');
    if (legacy) {
        try {
            await invoke('save_credential', { ...identity, password: atob(legacy) });
            store('saved_pwd', '');
        } catch { /* Never use the legacy value to connect. */ }
    }
    if (!auto) return false;
    const session = await invoke<NasSession>('get_nas_session');
    if (session.authenticated) return false;
    if (!await invoke<boolean>('has_saved_credential', identity)) return true;
    const result = await invoke<{ success: boolean }>('connect_engine', {
        ...identity, password: null, deviceName: read('device_name') || 'Sim-PC-1', remember: true,
    });
    if (!result.success) return true;
    store('connected_at', new Date().toISOString());
    notify();
    return false;
}

export default function Login() {
    const { t } = useTranslation();
    const { session, pending, setPending, autoFailed } = useOutletContext<SessionContext>();
    const [urls, setUrls] = useState(historyUrls);
    const [address, setAddress] = useState(() => read('nas_url') || read('server_url') || urls[0] || '');
    const [user, setUser] = useState(() => read('nas_user') || read('username'));
    const [device, setDevice] = useState(() => read('device_name') || 'Sim-PC-1');
    const [password, setPassword] = useState('');
    const [hint, setHint] = useState('');
    const [register, setRegister] = useState(false);
    const [remember, setRemember] = useState<boolean>();
    const [auto, setAuto] = useState(() => read('auto_login') === 'true');
    const [saved, setSaved] = useState(false);
    const [error, setError] = useState('');
    const [message, setMessage] = useState('');
    const [conflict, setConflict] = useState(false);
    const [rename, setRename] = useState('');
    const serverUrl = clean(address);
    const username = user.trim();
    const invalid = addressError(serverUrl);
    const keep = remember ?? (saved || auto);
    const signedIn = !!session?.authenticated;

    useEffect(() => {
        if (register || pending || signedIn || invalid || !username) return;
        let active = true;
        const timer = setTimeout(async () => {
            const exists = await invoke<boolean>('has_saved_credential', { serverUrl, username }).catch(() => false);
            if (active) setSaved(exists);
        }, 150);
        return () => { active = false; clearTimeout(timer); };
    }, [address, user, register, pending, signedIn, invalid, username, serverUrl]);

    function resetIdentity() {
        setPassword('');
        setHint('');
        setSaved(false);
        setRemember(undefined);
        setAuto(false);
        setConflict(false);
        setRename('');
        setError('');
        setMessage('');
    }

    async function logout() {
        setPending(true);
        setError('');
        try {
            if (!await invoke<boolean>('logout_engine')) throw new Error();
            for (const key of ['auto_login', 'connected_at', 'user_role', 'server_url', 'username', 'remember_pwd', 'saved_pwd']) store(key, '');
            resetIdentity();
            notify();
        } catch { setError(t('nas.logoutFailed')); }
        finally { setPending(false); }
    }

    async function submit(event: FormEvent) {
        event.preventDefault();
        if (pending || signedIn) return;
        if (invalid) return setError(t(invalid));
        if (!username || (!register && !device.trim())) return setError(t('nas.required'));
        if (register && username.length < 3) return setError(t('login.error_register_username_too_short'));
        if (register && password.length < 8) return setError(t('login.error_register_password_too_short'));
        setPending(true);
        setError('');
        setMessage('');
        const identity = { serverUrl, username };
        try {
            if (register) {
                const ok = await invoke<boolean>('register_engine', { ...identity, password, passwordHint: hint });
                if (!ok) return setError(t('login.error_register_failed'));
                resetIdentity();
                setRegister(false);
                setMessage(t('login.register_success'));
                return;
            }
            // Recheck on submit, including when the debounced lookup hasn't finished.
            const exists = !password && await invoke<boolean>('has_saved_credential', identity);
            if (!password && !exists) {
                setSaved(false);
                return setError(t('login.error_password_required'));
            }
            const rememberPassword = remember ?? (keep || exists);
            const result = await invoke<{ success: boolean }>('connect_engine', {
                ...identity, password: password || null, deviceName: device.trim(), remember: rememberPassword,
            });
            if (!result.success) return setError(t('login.error_auth_failed'));
            const history = [...new Set([serverUrl, ...urls])].slice(0, 5);
            setUrls(history);
            store('server_url_history', JSON.stringify(history));
            store('saved_pwd', '');
            store('nas_url', serverUrl);
            store('nas_user', username);
            store('device_name', device.trim());
            store('connected_at', new Date().toISOString());
            store('remember_pwd', rememberPassword ? 'true' : '');
            store('auto_login', keep && auto ? 'true' : '');
            resetIdentity();
            notify();
        } catch (e) {
            const raw = String(e);
            const match = raw.match(/LOGIN_HINT:(\d+):(.*)/);
            if (/NO_SAVED_CREDENTIAL/.test(raw)) {
                setSaved(false);
                setError(t('login.error_password_required'));
            } else if (match) {
                setError(`${t('login.failed_attempts', { count: Number(match[1]) })} · ${t('login.password_hint_label')}${match[2]}`);
            } else if (/ACCOUNT_DISABLED|账户已禁用/.test(raw)) setError(t('login.error_account_disabled'));
            else if (/plain HTTP|HTTPS port|HTTPS_REQUIRED|该端口需要/i.test(raw)) setError(t('nas.https'));
            else if (/<html|<!doctype|Network Error:.*NAS/i.test(raw)) setError(t('login.error_server_unreachable'));
            else if (/密码错误/.test(raw)) setError(t('login.error_login_invalid_credentials'));
            else {
                setConflict(register && /already exists|already taken|409|已存在/i.test(raw));
                setError(resolveAuthError(raw, register, t));
            }
        } finally { setPending(false); }
    }

    async function renameAccount() {
        setPending(true);
        try {
            if (!await invoke<boolean>('rename_local_account', { oldUsername: username, newUsername: rename.trim() })) throw new Error();
            setUser(rename.trim());
            resetIdentity();
            setMessage(t('login.rename_success'));
        } catch (e) { setError(t('login.error_rename_failed', { detail: String(e) })); }
        finally { setPending(false); }
    }

    return <section className="glass-panel">
        <div className="nas-row">
            <h2>{t('nas.account')}</h2>
            <span className="nas-status" data-online={signedIn && session.connected}>
                {t(pending ? 'nas.busy' : !session ? 'nas.unknown' : !signedIn ? 'nas.offline' : session.connected ? 'nas.online' : 'nas.disconnected')}
            </span>
        </div>
        {signedIn ? <div className="nas-row">
            <div><strong>{session.username}</strong><p>{session.server_url}</p></div>
            <button className="btn-ghost" disabled={pending} onClick={logout}>{t('nas.logout')}</button>
        </div> : <form onSubmit={submit}>
            {autoFailed && <p>{t('nas.autoFailed')}</p>}
            <fieldset disabled={pending}>
                <div className="nas-fields">
                    <label>{t('login.server_url')}<input className="modern-input" list="nas-history" placeholder="https://nas.example.com" value={address} onChange={e => { resetIdentity(); setAddress(e.target.value); }} /></label>
                    <datalist id="nas-history">{urls.map(url => <option key={url} value={url} />)}</datalist>
                    <label>{t('login.username')}<input className="modern-input" autoComplete="off" value={user} onChange={e => { resetIdentity(); setUser(e.target.value); }} /></label>
                    <label>{t('nas.password')}<input className="modern-input" type="password" autoComplete="off" placeholder={t(register ? 'nas.minimum' : saved ? 'login.placeholder_password_saved' : 'nas.enter')} value={password} onChange={e => setPassword(e.target.value)} /></label>
                    {register ? <label>{t('login.password_hint')}<input className="modern-input" placeholder={t('login.password_hint_warning')} value={hint} onChange={e => setHint(e.target.value)} /></label>
                        : <label>{t('nas.device')}<input className="modern-input" value={device} onChange={e => setDevice(e.target.value)} /></label>}
                </div>
                {/^http:\/\//i.test(serverUrl) && <p className="nas-warning">{t(invalid || 'nas.lan')}</p>}
                {!register && <div className="nas-options">
                    <label><input type="checkbox" checked={keep} onChange={e => { setRemember(e.target.checked); if (!e.target.checked) setAuto(false); }} />{t('nas.remember')}</label>
                    <label><input type="checkbox" checked={auto} onChange={e => { setAuto(e.target.checked); if (e.target.checked) setRemember(true); }} />{t('nas.auto')}</label>
                </div>}
                <div className="nas-options">
                    <button className="btn-primary" type="submit">{t(register ? 'nas.register' : 'nas.login')}</button>
                    <button className="btn-ghost" type="button" onClick={() => { resetIdentity(); setRegister(!register); }}>{t(register ? 'nas.back' : 'nas.register')}</button>
                </div>
                {conflict && <div className="nas-options">
                    <input className="modern-input" placeholder={t('login.rename_placeholder')} value={rename} onChange={e => setRename(e.target.value)} />
                    <button type="button" className="btn-ghost" disabled={!rename.trim() || rename.trim() === username} onClick={renameAccount}>{t('login.conflict_rename')}</button>
                </div>}
            </fieldset>
        </form>}
        {error && <p role="alert">{error}</p>}
        {message && <p role="status">{message}</p>}
    </section>;
}
