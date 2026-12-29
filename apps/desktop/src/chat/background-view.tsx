import { useStore } from "zustand";
import { AppLogo } from "./applogo-view.tsx";
import { openReader } from "./reader.ts";
import { ApprovalActions, ApprovalFields } from "./approval-items-view.tsx";
import { AllParameters } from "./approval-params-view.tsx";
import { forRoutine, onlyOnce } from "./approval-cards.ts";
import { showsAll } from "./approvals.ts";
import { shownWhole, WholeFields } from "./whole-fields.tsx";
import { answerWorkById, type HeldQuestion } from "../bar/work.ts";

const SAID = { allow: "Allowed once. The work goes on.", session: "Allowed for the rest of this chat. The work goes on.", always: "Allowed, and always allowed from now on. The work goes on.", deny: "Denied. The work goes on without it.", grant: "Allowed for this routine. The work goes on." };
export interface BackgroundQuestions { session: string | null; questions: HeldQuestion[]; first: string | null; chatApproval: boolean }
export function BackgroundView({ value }: { value: BackgroundQuestions }) {
  return <><div className="dmuted">{value.first ? "Background work is waiting for you" : "Background work"}</div>{value.questions.map(question => question.withdrawn || question.answer
    ? <div className="dmuted" key={question.query_id}>{question.withdrawn ? `${question.action} with ${question.app}: no longer waiting` : SAID[forRoutine(question.action) && question.answer === "allow" ? "grant" : question.answer ?? "deny"]}</div>
    : <BackgroundCard key={question.query_id} question={question} session={value.session} shortcut={question.query_id === value.first && !value.chatApproval} />)}</>;
}

function BackgroundCard({ question, session, shortcut }: { question: HeldQuestion; session: string | null; shortcut: boolean }) {
  const whole = showsAll(question.action), seen = useStore(shownWhole, cards => cards.has(question.query_id));
  return <div className="dcard" data-q={question.query_id}><div className="head"><AppLogo app={question.app} /><div className="dcol"><b>{question.action}?</b><small>Background work asks first</small></div></div>{whole ? <WholeFields id={question.query_id} fields={question.fields} /> : <ApprovalFields openReader={openReader} fields={question.fields} />}<AllParameters json={question.arguments} /><ApprovalActions once={onlyOnce(question.action)} answer={decision => void answerWorkById(session, question.query_id, decision)} shortcuts={shortcut} seen={whole ? seen : null} /></div>;
}
