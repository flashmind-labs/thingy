// The model makers' logos, from LobeHub's icon set (MIT): see brands/LICENSE.
import type { MakerLogo } from "../settings/models-state.ts";
import ai2 from "./brands/ai2.svg";
import ai21 from "./brands/ai21.svg";
import aionlabs from "./brands/aionlabs.svg";
import arcee from "./brands/arcee.svg";
import baidu from "./brands/baidu.svg";
import bytedance from "./brands/bytedance.svg";
import claude from "./brands/claude.svg";
import cohere from "./brands/cohere.svg";
import deepseek from "./brands/deepseek.svg";
import gemini from "./brands/gemini.svg";
import gemma from "./brands/gemma.svg";
import hunyuan from "./brands/hunyuan.svg";
import ibm from "./brands/ibm.svg";
import inception from "./brands/inception.svg";
import kimi from "./brands/kimi.svg";
import ling from "./brands/ling.svg";
import liquid from "./brands/liquid.svg";
import longcat from "./brands/longcat.svg";
import meta from "./brands/meta.svg";
import microsoft from "./brands/microsoft.svg";
import minimax from "./brands/minimax.svg";
import mistral from "./brands/mistral.svg";
import morph from "./brands/morph.svg";
import nousresearch from "./brands/nousresearch.svg";
import nova from "./brands/nova.svg";
import nvidia from "./brands/nvidia.svg";
import openai from "./brands/openai.svg";
import openrouter from "./brands/openrouter.svg";
import perplexity from "./brands/perplexity.svg";
import qwen from "./brands/qwen.svg";
import reka from "./brands/reka.svg";
import relace from "./brands/relace.svg";
import sakana from "./brands/sakana.svg";
import stepfun from "./brands/stepfun.svg";
import upstage from "./brands/upstage.svg";
import xai from "./brands/xai.svg";
import xiaomimimo from "./brands/xiaomimimo.svg";
import zai from "./brands/zai.svg";

/// Each maker's logo as SVG markup, in its own colours or in the text colour.
export const MAKER_LOGO_SVG: Readonly<Record<MakerLogo, string>> = {
  ai2, ai21, aionlabs, arcee, baidu, bytedance, claude, cohere, deepseek, gemini, gemma, hunyuan, ibm, inception, kimi,
  ling, liquid, longcat, meta, microsoft, minimax, mistral, morph, nousresearch, nova, nvidia, openai, openrouter,
  perplexity, qwen, reka, relace, sakana, stepfun, upstage, xai, xiaomimimo, zai,
};
