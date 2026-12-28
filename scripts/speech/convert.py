"""Shrinks one of NVIDIA's streaming speech models to what letters-speech runs.

    python convert.py nemotron-speech-streaming-en-0.6b.nemo out/

Writes four files: `encoder.onnx` with its weights in `encoder.data`, `decoder.onnx`, and `speech.json`, which
holds the words the model writes with and how sound is cut for it. Needs nemo_toolkit[asr], onnx, onnxruntime
and onnxscript, and about three times the size of the model in memory.
"""

import argparse
import gc
import json
import subprocess
import sys
import tempfile
from pathlib import Path

import numpy as np
import onnx
from onnx import numpy_helper

OPSET = 23
# What the encoder sees around a stretch of sound, in steps of 80 ms: 5.6 s before it, and 0.56 s at a time.
BEFORE, AFTER = 70, 6
# The weights are 8 bits wide, so a tensor smaller than this is not worth a place in the file of weights.
SMALL = 1024
# rten maps the weights into memory and reads them where they lie. It opens no file of weights that is not
# named `.data`.
ALIGNED = 64


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("model", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--step", choices=["export", "fold", "shrink", "write"], help=argparse.SUPPRESS)
    parser.add_argument("--work", type=Path, help=argparse.SUPPRESS)
    asked = parser.parse_args()

    if asked.step:
        return globals()[asked.step](asked.model, asked.work, asked.out)
    asked.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=asked.out) as work:
        # Each step holds the whole model, so each has a process of its own that gives the memory back.
        for step in ["export", "fold", "shrink", "write"]:
            subprocess.run([sys.executable, __file__, asked.model, asked.out, "--step", step, "--work", work], check=True)
    for file in sorted(asked.out.iterdir()):
        print(f"{file.name}: {file.stat().st_size:,} bytes")


def export(source, work, out):
    """Writes the encoder and the decoder as ONNX, and what the program has to know of them."""
    import nemo.collections.asr as nemo_asr
    import torch
    from nemo.core.classes.common import typecheck

    typecheck.set_typecheck_enabled(False)
    model = nemo_asr.models.ASRModel.restore_from(str(source), map_location="cpu").eval()
    encoder = model.encoder
    for module in encoder.modules():
        # One Attention node in place of the many that make it up.
        if hasattr(module, "use_pytorch_sdpa"):
            module.use_pytorch_sdpa, module.use_pytorch_sdpa_backends = True, None
    encoder.set_default_att_context_size([BEFORE, AFTER])
    encoder.setup_streaming_params(chunk_size=AFTER + 1, shift_size=AFTER + 1)
    cut = encoder.streaming_cfg
    frames, again = cut.chunk_size[1], cut.pre_encode_cache_size[1]
    # A model of many languages is told which one it hears, by a number that joins the encoder's output.
    prompts = dict(model.cfg.get("model_defaults", {}).get("prompt_dictionary", {}) or {})

    class Step(torch.nn.Module):
        def __init__(self):
            super().__init__()
            self.encoder = encoder
            self.prompt = model.prompt_kernel if prompts else None

        def forward(self, sound, real, channel, time, length, prompt=None):
            # How much of `sound` is real: the model writes the full stop of a sentence only once it is shown
            # that nothing follows, and silence does not show it that.
            heard, steps, channel, time, length = self.encoder.cache_aware_stream_step(
                processed_signal=sound,
                processed_signal_length=real.to(torch.int64),
                cache_last_channel=channel,
                cache_last_time=time,
                cache_last_channel_len=length,
                keep_all_outputs=False,
                drop_extra_pre_encoded=cut.drop_extra_pre_encoded,
            )
            if self.prompt is not None:
                told = torch.nn.functional.one_hot(prompt, model.num_prompts).to(heard.dtype)
                told = told.unsqueeze(1).expand(-1, heard.shape[2], -1)
                heard = self.prompt(torch.cat([heard.transpose(1, 2), told], dim=-1)).transpose(1, 2)
            return heard, steps.to(torch.int32), channel, time, length

    channel, time, length = encoder.get_initial_cache_state(batch_size=1)
    sound = torch.zeros(1, model.cfg.preprocessor.features, frames + again)
    real = torch.full((1,), frames + again, dtype=torch.int32)
    given = (sound, real, channel, time, length) + ((torch.zeros(1, dtype=torch.int64),) if prompts else ())
    names = ["sound", "real", "channel", "time", "length"] + (["prompt"] if prompts else [])
    gives = ["heard", "steps", "channel_next", "time_next", "length_next"]
    save_graph(Step().eval(), given, work / "encoder.onnx", names, gives)

    decoder = model.decoder_joint.eval()
    for module in decoder.modules():
        if hasattr(module, "_prepare_for_export") and module is not decoder:
            module._prepare_for_export(noreplace=True)
    state = torch.zeros(model.decoder.pred_rnn_layers, 1, model.decoder.pred_hidden)
    one = torch.ones(1, dtype=torch.int32)
    given = (torch.zeros(1, channel.shape[3], 1), one.view(1, 1), one, state, state.clone())
    names = ["heard", "last", "count", "state", "cell"]
    save_graph(decoder, given, work / "decoder.onnx", names, ["scores", "counted", "state_next", "cell_next"])

    held = model.cfg.preprocessor
    pieces = model.tokenizer.ids_to_tokens(range(model.tokenizer.vocab_size)) if hasattr(model, "tokenizer") else list(model.cfg.labels)
    told = {
        "pieces": pieces,
        "frames": frames,
        "again": again,
        "channel": list(channel.shape),
        "time": list(time.shape),
        "state": list(state.shape),
        "mel": {
            "bands": held.features,
            "fft": held.n_fft,
            "window": round(held.window_size * held.sample_rate),
            "hop": round(held.window_stride * held.sample_rate),
        },
        "prompts": prompts,
    }
    (work / "speech.json").write_text(json.dumps(told, ensure_ascii=False))


def save_graph(module, given, path, inputs, outputs):
    import torch

    with torch.no_grad():
        torch.onnx.export(
            module, tuple(given), str(path), input_names=inputs, output_names=outputs, opset_version=OPSET, dynamo=True
        )


def fold(_, work, out):
    """Works out what follows from the weights alone, so that they are kept in the shape they are used in."""
    import onnx_ir as ir
    from onnxscript import optimizer

    model = ir.serde.deserialize_model(onnx.load(work / "decoder.onnx"))
    optimizer.fold_constants(model, input_size_limit=2**31, output_size_limit=2**31)
    ir.passes.common.RemoveUnusedNodesPass()(model)
    onnx.save(ir.serde.serialize_model(model), out / "decoder.onnx")

    model = onnx.load(work / "encoder.onnx")
    reshape_weights(model.graph)
    write_out(model, work / "folded.onnx", work / "folded.data")


def reshape_weights(graph):
    held = {tensor.name: tensor for tensor in graph.initializer}
    kept = []
    for node in graph.node:
        if node.op_type not in ("Squeeze", "Transpose") or any(name not in held for name in node.input):
            kept.append(node)
            continue
        weights = numpy_helper.to_array(held[node.input[0]])
        if node.op_type == "Transpose":
            weights = weights.transpose(*next(kind.ints for kind in node.attribute if kind.name == "perm"))
        else:
            weights = weights.squeeze(tuple(numpy_helper.to_array(held[node.input[1]])))
        held[node.output[0]] = numpy_helper.from_array(np.ascontiguousarray(weights), node.output[0])
    used = {name for node in kept for name in node.input}
    del graph.node[:], graph.initializer[:]
    graph.node.extend(kept)
    graph.initializer.extend(tensor for name, tensor in held.items() if name in used)


def shrink(_, work, out):
    from onnxruntime.quantization import QuantType, quantize_dynamic

    # Seven bits of the eight: processors without instructions made for this lose sums of the full range.
    quantize_dynamic(
        work / "folded.onnx",
        work / "shrunk.onnx",
        op_types_to_quantize=["MatMul"],
        weight_type=QuantType.QInt8,
        per_channel=True,
        reduce_range=True,
        use_external_data_format=True,
        extra_options={"MatMulConstBOnly": True},
    )


def write(_, work, out):
    write_out(onnx.load(work / "shrunk.onnx"), out / "encoder.onnx", out / "encoder.data")
    (out / "speech.json").write_bytes((work / "speech.json").read_bytes())


def write_out(model, path, weights):
    """Saves `model` with its larger tensors in `weights`, each at an address that can be read in place."""
    with open(weights, "wb") as file:
        for tensor in model.graph.initializer:
            held = numpy_helper.to_array(tensor)
            if held.nbytes < SMALL:
                continue
            file.write(b"\0" * (-file.tell() % ALIGNED))
            place = {"location": weights.name, "offset": file.tell(), "length": held.nbytes}
            file.write(held.tobytes())
            left = onnx.TensorProto(name=tensor.name, data_type=tensor.data_type, dims=tensor.dims)
            left.data_location = onnx.TensorProto.EXTERNAL
            for key, value in place.items():
                left.external_data.add(key=key, value=str(value))
            tensor.CopyFrom(left)
            gc.collect()
    path.write_bytes(model.SerializeToString())


if __name__ == "__main__":
    main()
