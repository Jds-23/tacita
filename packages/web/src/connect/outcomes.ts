import { ErrorCode, type Outcome } from "../../../connect/src/protocol";
import { messageOf } from "../errors";
import { InvalidRequest } from "./channel";

export const DECLINED: Outcome = { kind: "failed", error: { code: ErrorCode.declined, message: "The user declined the request." } };
const BROKEN: Outcome = { kind: "failed", error: { code: ErrorCode.internal, message: "The wallet could not complete the request." } };

export const failureOf = (error: unknown): Outcome =>
  error instanceof InvalidRequest ? { kind: "failed", error: { code: ErrorCode.invalid, message: messageOf(error) } } : BROKEN;
