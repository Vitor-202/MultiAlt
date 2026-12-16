import { useId } from "react";
import { useStore } from "../../store";
import { invoke } from "@tauri-apps/api/core";
import { tr, useTr } from "../../i18n/text";

/**
 * `General.JoinFriendsByFollowing` (padrão ligado): entrar no jogo de um amigo
 * **seguindo** ele (`RequestFollowUser`), como o Roblox Account Manager antigo
 * fazia, em vez de pedir o servidor exato (`RequestGameJob` + Job ID).
 *
 * Por quê (14/10/2026): um usuário relatou CAPTCHA em toda entrada das alts no
 * MultiAlt, enquanto "entrar pelo amigo" no RAM antigo entrava sem nada. A
 * diferença entre os dois era só essa: o antigo segue o usuário e o Roblox
 * escolhe; o MultiAlt pedia o servidor do amigo pelo Job ID.
 */
export function useJoinByFollowing(): [boolean, (value: boolean) => void] {
  const store = useStore();
  const on = store.settings?.General?.JoinFriendsByFollowing !== "false";
  const set = (value: boolean) => {
    invoke("update_setting", { section: "General", key: "JoinFriendsByFollowing", value: value ? "true" : "false" })
      .then(() => store.reloadSettings())
      .catch((e) => store.addToast(tr("Could not save: {{error}}", { error: String(e) })));
  };
  return [on, set];
}

/**
 * O interruptor nas abas Amigos e Seguir, com a explicação do CAPTCHA.
 *
 * Por baixo é um checkbox de verdade (o leitor de tela e os testes o acham
 * como "checkbox" pelo rótulo); o que se vê é o interruptor do app
 * (`ui-switch`), com o anel de foco quando o teclado chega nele.
 */
export function JoinByFollowingToggle({ className = "" }: { className?: string }) {
  const t = useTr();
  const [on, set] = useJoinByFollowing();
  const id = useId();
  return (
    <label data-testid="join-by-following" className={`cg-switch ${className}`}>
      <input
        type="checkbox"
        checked={on}
        onChange={(e) => set(e.target.checked)}
        aria-labelledby={`${id}-label`}
        aria-describedby={`${id}-hint`}
        className="sr-only"
      />
      <span aria-hidden="true" data-on={on} className="ui-switch" />
      <span className="min-w-0">
        <span id={`${id}-label`} className="ui-label block">
          {t("Join through the player's profile")}
        </span>
        <span id={`${id}-hint`} className="ui-hint block">
          {t(
            "Joins the way the Roblox website does: Roblox puts the account in the player's server by itself. Turn it off to ask for the exact server."
          )}
        </span>
      </span>
    </label>
  );
}
