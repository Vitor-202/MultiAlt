import "@testing-library/jest-dom/vitest";
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { FaqDialog } from "./FaqDialog";

afterEach(cleanup);

describe("FaqDialog", () => {
  it("renders nothing while closed", () => {
    render(<FaqDialog open={false} onClose={vi.fn()} onReplayWalkthrough={vi.fn()} />);
    expect(screen.queryByTestId("faq-dialog")).not.toBeInTheDocument();
  });

  it("lists the questions as local text", () => {
    render(<FaqDialog open onClose={vi.fn()} onReplayWalkthrough={vi.fn()} />);
    expect(screen.getByRole("dialog")).toBeInTheDocument();
    expect(screen.getByText("How do I add an account?")).toBeInTheDocument();
    expect(screen.getByText("Where are my accounts stored?")).toBeInTheDocument();
    expect(screen.getAllByRole("term").length).toBeGreaterThanOrEqual(5);
  });

  it("keeps the walkthrough one click away", async () => {
    const onClose = vi.fn();
    const onReplay = vi.fn();
    render(<FaqDialog open onClose={onClose} onReplayWalkthrough={onReplay} />);
    await userEvent.click(screen.getByRole("button", { name: "Replay the walkthrough" }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onReplay).toHaveBeenCalledTimes(1);
  });

  it("closes from the X", async () => {
    const onClose = vi.fn();
    render(<FaqDialog open onClose={onClose} onReplayWalkthrough={vi.fn()} />);
    await userEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(onClose).toHaveBeenCalled();
  });
});
