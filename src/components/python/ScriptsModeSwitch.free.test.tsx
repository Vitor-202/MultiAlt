import "@testing-library/jest-dom/vitest";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";

// A build grátis: o modo Python continua à vista, com o selo, e leva ao upgrade.
vi.mock("../../upgrade/edition", () => ({ IS_PRO_BUILD: false }));

import { ScriptsModeSwitch } from "./ScriptsModeSwitch";
import { ENABLE_PYTHON_SCRIPTS } from "../../featureFlags";
import { resetPlansRequest } from "../../upgrade/upgradeDialogState";
import * as upgrade from "../../upgrade/upgradeDialogState";

afterEach(() => {
  cleanup();
  resetPlansRequest();
  vi.restoreAllMocks();
});

describe("ScriptsModeSwitch in the free build", () => {
  it("turns the Python feature flag off", () => {
    expect(ENABLE_PYTHON_SCRIPTS).toBe(false);
  });

  it("shows the Python option with the PRO badge and opens the upgrade instead of switching", async () => {
    const open = vi.spyOn(upgrade, "openUpgradeDialog");
    const onChange = vi.fn();
    render(<ScriptsModeSwitch mode="javascript" onChange={onChange} />);
    const python = screen.getByRole("tab", { name: /Window and launch automation \(Python\)/ });
    expect(within(python).getByTestId("pro-badge")).toBeInTheDocument();
    await userEvent.click(python);
    expect(open).toHaveBeenCalledWith("python_scripts");
    expect(onChange).not.toHaveBeenCalled();
  });

  it("still switches to the JavaScript mode normally", async () => {
    const onChange = vi.fn();
    render(<ScriptsModeSwitch mode="javascript" onChange={onChange} />);
    await userEvent.click(screen.getByRole("tab", { name: /MultiAlt automation \(JavaScript\)/ }));
    expect(onChange).toHaveBeenCalledWith("javascript");
  });
});
