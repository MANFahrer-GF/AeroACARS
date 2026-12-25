// Zustimmung zur PMDG-Freischaltung und Lage je Variante. Einrichtung und
// Einstellungen zeigen denselben Baustein.
import { useTranslation } from "react-i18next";
import { lageAnzeige, type PmdgFreischaltung } from "../lib/pmdgFreischaltung";
import { Badge } from "./ui";

export function PmdgVarianten({
  stand,
  setzen,
  fehler,
}: {
  stand: PmdgFreischaltung;
  setzen: (an: boolean) => Promise<void>;
  fehler: boolean;
}) {
  const { t } = useTranslation();
  const an = stand.zustimmung === true;
  const mehrereSims = new Set(stand.varianten.map((v) => v.simulator)).size > 1;
  return (
    <div className="pmdg-frei">
      <label className="settings__checkbox">
        <input type="checkbox" checked={an} onChange={(e) => void setzen(e.target.checked)} />
        <span>
          <strong>{t("pmdg_frei.schalter")}</strong>
          <span className="settings__row-hint">{t("pmdg_frei.schalter_hint")}</span>
        </span>
      </label>
      {fehler && (
        <p className="settings__row-hint" role="alert">
          {t("pmdg_frei.speichern_fehler")}
        </p>
      )}
      {stand.varianten.length > 0 ? (
        <ul className="pmdg-frei__liste">
          {stand.varianten.map((v) => {
            const l = lageAnzeige(v, an);
            return (
              <li key={v.id}>
                <span className="pmdg-frei__name">
                  <strong>{v.name}</strong>
                  {v.auch && <span className="pmdg-frei__auch">{t("pmdg_frei.auch", { liste: v.auch })}</span>}
                  {mehrereSims && <span className="pmdg-frei__auch">{v.simulator}</span>}
                </span>
                <Badge tone={l.ton}>{t(`pmdg_frei.lage.${l.schluessel}`)}</Badge>
              </li>
            );
          })}
        </ul>
      ) : (
        <p className="settings__row-hint">{t("pmdg_frei.keine")}</p>
      )}
      {stand.varianten.some((v) => lageAnzeige(v, an).schluessel === "verworfen") && (
        <p className="settings__row-hint">{t("pmdg_frei.cdu")}</p>
      )}
    </div>
  );
}
