import type { ReactNode } from "react";
import { ChevronRight, FileText, File as FileIcon, Globe, KeyRound, Package, Plus, Smartphone, UserPlus } from "lucide-react";
import { useEscapeStack } from "../../hooks/useEscapeStack";
import { usePrompt } from "../../hooks/usePrompt";
import { useTr } from "../../i18n/text";
import { useStore } from "../../store";
import { ProBadge } from "../../upgrade/ProBadge";
import { openUpgradeDialog } from "../../upgrade/upgradeDialogState";
import { quickAddAccount } from "../../utils/quickAdd";
import { Dialog } from "../ui/Dialog";

interface AddAccountDialogProps {
  open: boolean;
  onClose: () => void;
}

/** Uma entrada do diálogo. */
interface Entry {
  key: string;
  title: string;
  hint?: string;
  icon: ReactNode;
  badge?: ReactNode;
  recommended?: boolean;
  run: () => void | Promise<void>;
}

/**
 * "Add Account": as portas para pôr uma conta no app. Oferece o mesmo
 * conjunto do menu `Add` da toolbar (mexeu num, mexe no outro). Toda entrada
 * fecha o diálogo antes de agir; nenhuma lida com senha aqui — quem guarda é
 * o backend, pelo caminho de cada fluxo.
 */
export function AddAccountDialog({ open, onClose }: AddAccountDialogProps) {
  useEscapeStack(open, onClose);
  const askForLine = usePrompt();
  const store = useStore();
  const t = useTr();

  if (!open) return null;

  const openImport = (tab: "cookie" | "userpass" | "legacy") => {
    store.setImportDialogTab(tab);
    store.setImportDialogOpen(true);
  };

  const quickAdd = async () => {
    const text = await askForLine(
      "Paste a .ROBLOSECURITY cookie — it signs in as that account, and you find it in your browser's DevTools › Application › Cookies on roblox.com — or type a username to add it without a session."
    );
    if (text === null || !text.trim()) return;
    await quickAddAccount(text, store);
  };

  const signIn: Entry[] = [
    {
      key: "quick",
      title: t("Quick Add"),
      hint: t("Paste a cookie, or type a username to add it without a session"),
      icon: <Plus size={15} />,
      run: quickAdd,
    },
    {
      key: "browser",
      title: t("Browser Login"),
      hint: t("Sign in on roblox.com in a secure window — the easiest way to start"),
      icon: <Globe size={15} />,
      recommended: true,
      run: () => store.openLoginBrowser(),
    },
    {
      key: "userpass",
      title: t("User:Pass Login"),
      hint: t("Sign in from username:password lines"),
      icon: <KeyRound size={15} />,
      run: () => openImport("userpass"),
    },
    {
      key: "quicklogin",
      title: t("Quick Login"),
      hint: t("Approve a code on a phone or PC already signed in"),
      icon: <Smartphone size={15} />,
      run: () => store.setQuickLoginOpen(true),
    },
  ];

  const imports: Entry[] = [
    {
      key: "cookie",
      title: t("Import Cookie"),
      hint: t("Paste .ROBLOSECURITY cookies, one per line"),
      icon: <FileIcon size={15} />,
      run: () => openImport("cookie"),
    },
    {
      key: "legacy",
      title: t("Bring in an old account file"),
      hint: t("Merge an AccountData.json from an older install"),
      icon: <FileText size={15} />,
      run: () => openImport("legacy"),
    },
  ];

  const create: Entry[] = [
    {
      key: "create",
      title: t("Fill sign-up form"),
      hint: t("The app fills in Roblox's sign-up form for you. You solve the CAPTCHA, verify the account and press Create Account."),
      icon: <UserPlus size={15} />,
      badge: <ProBadge feature="account_creator" />,
      run: () => (openUpgradeDialog("account_creator")),
    },
  ];

  const versions: Entry = {
    key: "versions",
    title: t("Roblox Versions"),
    hint: t("Manage installed versions"),
    icon: <Package size={15} />,
    run: () => store.setVersionsDialogOpen(true),
  };

  const pick = (entry: Entry) => {
    onClose();
    void entry.run();
  };

  const row = (entry: Entry) => (
    <button
      key={entry.key}
      type="button"
      className="add-opt"
      aria-label={entry.title}
      data-recommended={entry.recommended ? "" : undefined}
      onClick={() => pick(entry)}
    >
      <span className="add-opt-icon" aria-hidden="true">
        {entry.icon}
      </span>
      <span className="add-opt-text">
        <span className="add-opt-title">
          <span>{entry.title}</span>
          {entry.badge}
        </span>
        {entry.hint ? <span className="add-opt-hint">{entry.hint}</span> : null}
      </span>
      <ChevronRight size={14} className="add-opt-chevron" aria-hidden="true" />
    </button>
  );

  return (
    <Dialog
      title={t("Add Account")}
      subtitle={t("How do you want to add the account?")}
      icon={<UserPlus size={16} />}
      onClose={onClose}
      layer="raised"
      size="md"
    >
      <div className="add-opts">
        {signIn.map(row)}
        <div role="separator" className="add-sep" />
        {imports.map(row)}
        <div role="separator" className="add-sep" />
        <div className="add-group-label">{t("No account yet? Get a new one")}</div>
        {create.map(row)}
        <div role="separator" className="add-sep" />
        {row(versions)}
      </div>
    </Dialog>
  );
}
