/*!
 * The model makers' logos are from @lobehub/icons-static-svg 1.107.0
 * (https://github.com/lobehub/lobe-icons). Each logo is a trademark of its owner.
 *
 * MIT License
 *
 * Copyright (c) 2023 LobeHub
 *
 * Permission is hereby granted, free of charge, to any person obtaining a copy
 * of this software and associated documentation files (the "Software"), to deal
 * in the Software without restriction, including without limitation the rights
 * to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
 * copies of the Software, and to permit persons to whom the Software is
 * furnished to do so, subject to the following conditions:
 *
 * The above copyright notice and this permission notice shall be included in all
 * copies or substantial portions of the Software.
 *
 * THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
 * IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
 * FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
 * AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
 * LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
 * OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
 * SOFTWARE.
 */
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
import elevenlabs from "./brands/elevenlabs.svg";
import fal from "./brands/fal.svg";
import firecrawl from "./brands/firecrawl.svg";
import gemini from "./brands/gemini.svg";
import gemma from "./brands/gemma.svg";
import hunyuan from "./brands/hunyuan.svg";
import ibm from "./brands/ibm.svg";
import inception from "./brands/inception.svg";
import kimi from "./brands/kimi.svg";
import kling from "./brands/kling.svg";
import ling from "./brands/ling.svg";
import liquid from "./brands/liquid.svg";
import longcat from "./brands/longcat.svg";
import meshy from "./brands/meshy.svg";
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
import venice from "./brands/venice.svg";
import xai from "./brands/xai.svg";
import xiaomimimo from "./brands/xiaomimimo.svg";
import zai from "./brands/zai.svg";

/// Each maker's or service's logo as SVG markup, in its own colours or in the text colour.
export const MAKER_LOGO_SVG: Readonly<Record<MakerLogo, string>> = {
  ai2, ai21, aionlabs, arcee, baidu, bytedance, claude, cohere, deepseek, elevenlabs, fal, firecrawl, gemini, gemma, hunyuan, ibm, inception, kimi,
  kling, ling, liquid, longcat, meshy, meta, microsoft, minimax, mistral, morph, nousresearch, nova, nvidia, openai, openrouter,
  perplexity, qwen, reka, relace, sakana, stepfun, upstage, venice, xai, xiaomimimo, zai,
};
