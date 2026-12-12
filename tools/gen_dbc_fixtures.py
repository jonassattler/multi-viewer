"""DBC fixtures checked against cantools, the reference reader.

Writes into testdata/generated/dbc/:
  layouts.dbc    random signal layouts (Intel and Motorola, 1-64 bits, signed, float32 and
                 float64, CAN FD lengths, extended identifiers, simple and extended
                 multiplexing), in Windows-1252
  layouts.json   what cantools reads from it: the definitions, and random frames decoded
                 raw and physical

With --dump PATH it prints cantools' view of any DBC file instead (for the cross-check over
testdata/external).

Run from tools/:  .venv/bin/python -I gen_dbc_fixtures.py
"""

import json
import math
import random
import sys
from pathlib import Path

import cantools

OUT = Path(__file__).resolve().parent.parent / "testdata" / "generated" / "dbc"
rng = random.Random(20261211)


def sawtooth(q):
    """DBC start bit of the bit at msb-first position q."""
    return (q // 8) * 8 + 7 - q % 8


def abs_bits(order, start, size):
    if order == 1:
        return [start + i for i in range(size)]
    msb0 = (start // 8) * 8 + 7 - start % 8
    return [sawtooth(q) for q in range(msb0, msb0 + size)]


def place(free, nbits, order, size):
    for _ in range(200):
        if order == 1:
            start = rng.randrange(0, nbits - size + 1)
        else:
            q = rng.randrange(0, nbits - size + 1)
            start = sawtooth(q)
        bits = abs_bits(order, start, size)
        if all(0 <= b < nbits and b in free for b in bits):
            for b in bits:
                free.discard(b)
            return start
    return None


def num(x):
    return repr(float(x)) if not float(x).is_integer() else str(int(x))


def gen_dbc():
    lines = [
        'VERSION "layouts"',
        "",
        "NS_ :",
        "\tCM_",
        "\tBA_DEF_",
        "\tBA_",
        "\tVAL_",
        "\tSIG_VALTYPE_",
        "\tSG_MUL_VAL_",
        "",
        "BS_:",
        "",
        "BU_: GW ECU",
        "",
    ]
    tail = []
    msg_id = 0x100
    for m in range(40):
        size = rng.choice([1, 3, 8, 8, 8, 12, 16, 20, 24, 32, 48, 64])
        nbits = size * 8
        extended = rng.random() < 0.3
        ident = (0x18000000 + m * 0x101) if extended else msg_id + m
        dbc_id = ident | 0x80000000 if extended else ident
        name = f"Msg{m}"
        lines.append(f"BO_ {dbc_id} {name}: {size} ECU")
        free = set(range(nbits))
        sigs = []
        mux = None
        if m % 5 == 0 and nbits >= 16:
            # Simple multiplexing: a 3-bit multiplexor and signals for values 0..3.
            order = rng.choice([0, 1])
            start = place(free, nbits, order, 3)
            if start is not None:
                mux = "Sel"
                lines.append(f' SG_ Sel M : {start}|3@{order}+ (1,0) [0|7] "" GW')
                sigs.append("Sel")
        for s in range(rng.randrange(1, 9)):
            kind = rng.random()
            order = rng.choice([0, 1])
            if kind < 0.1 and nbits >= 32:
                size_bits, valtype = 32, 1
            elif kind < 0.15 and nbits >= 64:
                size_bits, valtype = 64, 2
            else:
                size_bits, valtype = rng.choice([1, 2, 3, 7, 8, 9, 12, 15, 16, 17, 24, 31, 32, 33, 48, 63, 64]), 0
            if size_bits > nbits:
                continue
            # Multiplexed signals of different values may overlap; keep them apart anyway.
            start = place(free, nbits, order, size_bits)
            if start is None:
                continue
            signed = valtype == 0 and rng.random() < 0.5
            factor = rng.choice([1, 1, 0.5, 0.1, 0.001, 2, 0.0625, -1])
            offset = rng.choice([0, 0, -40, 100, 0.5, -1000])
            sname = f"S{m}_{s}"
            mx = ""
            if mux and rng.random() < 0.6:
                mx = f" m{rng.randrange(0, 4)}"
            unit = rng.choice(["", "°C", "km/h", "µs", "%", "rpm"])
            lines.append(
                f' SG_ {sname}{mx} : {start}|{size_bits}@{order}{"-" if signed else "+"} '
                f'({num(factor)},{num(offset)}) [0|0] "{unit}" GW'
            )
            sigs.append(sname)
            if valtype:
                tail.append(f"SIG_VALTYPE_ {dbc_id} {sname} : {valtype};")
            if valtype == 0 and size_bits <= 4 and rng.random() < 0.5:
                pairs = " ".join(f'{v} "state {v} – ä"' for v in range(1 << size_bits))
                tail.append(f"VAL_ {dbc_id} {sname} {pairs} ;")
            if rng.random() < 0.2:
                tail.append(f'CM_ SG_ {dbc_id} {sname} "Signal {sname}: Größe in {unit}";')
        if rng.random() < 0.3:
            tail.append(f'CM_ BO_ {dbc_id} "Message {name}";')
        tail.append(f'BA_ "GenMsgCycleTime" BO_ {dbc_id} {rng.choice([10, 20, 100, 1000])};')
        if size > 8:
            tail.append(f'BA_ "VFrameFormat" BO_ {dbc_id} {15 if extended else 14};')
        lines.append("")
    # Extended multiplexing: S3 is present for Sel=1 and selects S4 (2-3) or S5 (4-6, 9).
    ext = 0x80000000 | 0x1ABCDE
    lines += [
        f"BO_ {ext} ExtMux: 8 ECU",
        ' SG_ Sel M : 0|8@1+ (1,0) [0|255] "" GW',
        ' SG_ Sub m1M : 8|4@1+ (1,0) [0|15] "" GW',
        ' SG_ Low m2 : 16|8@1+ (1,0) [0|255] "" GW',
        ' SG_ High m3 : 31|12@0- (0.5,0) [0|0] "" GW',
        ' SG_ Always : 56|8@1+ (1,0) [0|255] "" GW',
        "",
    ]
    tail += [
        f"SG_MUL_VAL_ {ext} Sub Sel 1-1;",
        f"SG_MUL_VAL_ {ext} Low Sub 2-3;",
        f"SG_MUL_VAL_ {ext} High Sub 4-6, 9-9;",
    ]
    lines += [
        'BA_DEF_ BO_ "GenMsgCycleTime" INT 0 65535;',
        'BA_DEF_ BO_ "VFrameFormat" ENUM "StandardCAN","ExtendedCAN","reserved","reserved",'
        '"reserved","reserved","reserved","reserved","reserved","reserved","reserved",'
        '"reserved","reserved","reserved","StandardCAN_FD","ExtendedCAN_FD";',
        'BA_DEF_DEF_ "GenMsgCycleTime" 0;',
        'BA_DEF_DEF_ "VFrameFormat" "StandardCAN";',
    ]
    lines += tail
    return "\n".join(lines) + "\n"


def signal_json(s):
    return {
        "name": s.name,
        "start": s.start,
        "length": s.length,
        "byte_order": s.byte_order,
        "is_signed": s.is_signed,
        "is_float": s.is_float,
        "scale": s.scale,
        "offset": s.offset,
        "minimum": s.minimum,
        "maximum": s.maximum,
        "unit": s.unit or "",
        "choices": {str(int(k)): str(v) for k, v in (s.choices or {}).items()},
        "comment": s.comment,
        "multiplexer_ids": s.multiplexer_ids,
        "multiplexer_signal": s.multiplexer_signal,
        "is_multiplexer": s.is_multiplexer,
        "receivers": list(s.receivers),
    }


def message_json(m):
    return {
        "name": m.name,
        "frame_id": m.frame_id,
        "is_extended_frame": m.is_extended_frame,
        "is_fd": m.is_fd,
        "length": m.length,
        "cycle_time": m.cycle_time,
        "comment": m.comment,
        "senders": list(m.senders),
        "signals": [signal_json(s) for s in m.signals],
    }


def dump(db):
    return {
        "version": db.version,
        "nodes": [n.name for n in db.nodes],
        "messages": [message_json(m) for m in db.messages],
    }


def plain(v):
    if isinstance(v, float) and not math.isfinite(v):
        return None
    if hasattr(v, "value"):  # a NamedSignalValue
        v = v.value
    return v


def frames(db):
    out = {}
    for m in db.messages:
        rows = []
        mux = next((s for s in m.signals if s.is_multiplexer), None)
        for k in range(25):
            data = bytearray(rng.getrandbits(8) for _ in range(m.length))
            if k == 0:
                data = bytearray(m.length)
            elif k == 1:
                data = bytearray(b"\xff" * m.length)
            if m.name == "ExtMux" and k > 1:
                data[0] = rng.choice([0, 1, 1, 1, 1, 1])
                data[1] = rng.choice([2, 3, 4, 5, 6, 9, 9, 7]) | (rng.getrandbits(4) << 4)
            elif mux is not None and k > 1:
                # Mostly valid multiplexor values.
                v = rng.randrange(0, 5)
                bits = abs_bits(0 if mux.byte_order == "big_endian" else 1, mux.start, mux.length)
                for i, b in enumerate(reversed(bits) if mux.byte_order == "big_endian" else bits):
                    if (v >> i) & 1:
                        data[b // 8] |= 1 << (b % 8)
                    else:
                        data[b // 8] &= ~(1 << (b % 8))
            try:
                raw = m.decode(bytes(data), decode_choices=False, scaling=False)
                phys = m.decode(bytes(data), decode_choices=False, scaling=True)
            except Exception as e:  # an unknown multiplexor value
                rows.append({"data": data.hex(), "error": str(e)})
                continue
            rows.append(
                {
                    "data": data.hex(),
                    "raw": {k: plain(v) for k, v in raw.items()},
                    "phys": {k: plain(v) for k, v in phys.items()},
                }
            )
        out[m.name] = rows
    return out


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--dump":
        # cantools reads DBC files as cp1252 unless told otherwise; real files are often
        # UTF-8. Decode like the Rust parser: UTF-8 if valid, else cp1252.
        try:
            db = cantools.database.load_file(sys.argv[2], encoding="utf-8", strict=False)
        except UnicodeDecodeError:
            db = cantools.database.load_file(sys.argv[2], encoding="cp1252", strict=False)
        json.dump(dump(db), sys.stdout, ensure_ascii=False)
        return 0
    OUT.mkdir(parents=True, exist_ok=True)
    path = OUT / "layouts.dbc"
    path.write_bytes(gen_dbc().encode("cp1252"))
    db = cantools.database.load_file(str(path), encoding="cp1252", strict=True)
    result = dump(db)
    result["frames"] = frames(db)
    (OUT / "layouts.json").write_text(json.dumps(result, ensure_ascii=False) + "\n")
    n = sum(len(m.signals) for m in db.messages)
    print(f"layouts.dbc: {len(db.messages)} messages, {n} signals")
    return 0


if __name__ == "__main__":
    sys.exit(main())
