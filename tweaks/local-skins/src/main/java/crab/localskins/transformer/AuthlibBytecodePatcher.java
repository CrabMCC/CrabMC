package crab.localskins.transformer;

import java.io.ByteArrayOutputStream;
import java.io.DataOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/**
 * Zero-dependency, surgical JVM classfile patcher for unobfuscated Mojang Authlib classes:
 * 1. `com/mojang/authlib/yggdrasil/YggdrasilMinecraftSessionService.getPackedTextures(GameProfile)`
 *    (Minecraft 1.20.2 - 1.21.x - 26.3+): injects our local signed `textures` Property for the
 *    configured offline player even when IntegratedServer/offline mode provides an empty PropertyMap.
 * 2. `com/mojang/authlib/properties/Property.isSignatureValid(PublicKey)`
 *    (Minecraft 1.7.6 - 26.3+): accepts signatures issued by this agent's ephemeral RSA key.
 *
 * Prepended bytecode lengths are multiples of 4 bytes (16 and 12 bytes) so any switch alignment
 * is preserved, and StackMapTable frames remain valid under strict JVM verification (`-Xverify:all`).
 */
public final class AuthlibBytecodePatcher {
    private static final String BRIDGE_CLASS = "crab/localskins/compatibility/ModernAuthlibBridge";
    private static final String PROPERTY_CLASS = "com/mojang/authlib/properties/Property";

    private AuthlibBytecodePatcher() {}

    public static byte[] patchSessionService(byte[] classBytes) {
        return patchMethod(
                classBytes,
                "getPackedTextures",
                "(Lcom/mojang/authlib/GameProfile;)Lcom/mojang/authlib/properties/Property;",
                PatchMode.GET_PACKED_TEXTURES);
    }

    public static byte[] patchProperty(byte[] classBytes) {
        return patchMethod(
                classBytes,
                "isSignatureValid",
                "(Ljava/security/PublicKey;)Z",
                PatchMode.IS_SIGNATURE_VALID);
    }

    private enum PatchMode {
        GET_PACKED_TEXTURES,
        IS_SIGNATURE_VALID
    }

    private static byte[] patchMethod(
            byte[] src, String targetName, String targetDesc, PatchMode mode) {
        try {
            Cursor c = new Cursor(src);
            int magic = c.readInt();
            if (magic != 0xCAFEBABE) {
                return null;
            }
            int minorVersion = c.readU2();
            int majorVersion = c.readU2();

            int origCpCount = c.readU2();
            List<byte[]> cpEntries = new ArrayList<byte[]>(origCpCount + 16);
            String[] utf8s = new String[origCpCount];
            cpEntries.add(null); // index 0 unused

            for (int i = 1; i < origCpCount; i++) {
                int start = c.pos;
                int tag = c.readU1();
                switch (tag) {
                    case 1: { // Utf8
                        int len = c.readU2();
                        String s = new String(src, c.pos, len, StandardCharsets.UTF_8);
                        utf8s[i] = s;
                        c.pos += len;
                        cpEntries.add(slice(src, start, c.pos));
                        break;
                    }
                    case 3: // Integer
                    case 4: // Float
                    case 9: // Fieldref
                    case 10: // Methodref
                    case 11: // InterfaceMethodref
                    case 12: // NameAndType
                    case 17: // Dynamic
                    case 18: // InvokeDynamic
                        c.pos += 4;
                        cpEntries.add(slice(src, start, c.pos));
                        break;
                    case 5: // Long
                    case 6: // Double
                        c.pos += 8;
                        cpEntries.add(slice(src, start, c.pos));
                        cpEntries.add(null); // 2-slot entry
                        i++;
                        break;
                    case 7: // Class
                    case 8: // String
                    case 16: // MethodType
                    case 19: // Module
                    case 20: // Package
                        c.pos += 2;
                        cpEntries.add(slice(src, start, c.pos));
                        break;
                    case 15: // MethodHandle
                        c.pos += 3;
                        cpEntries.add(slice(src, start, c.pos));
                        break;
                    default:
                        return null;
                }
            }

            // Prepare new constant pool entries we may need
            CpBuilder cp = new CpBuilder(cpEntries, utf8s);
            int cpBridgeMethod;
            int cpPropertyClass = -1;
            int cpObjectClass = -1;
            int cpStackMapTableUtf8 = cp.findOrAddUtf8("StackMapTable");

            if (mode == PatchMode.GET_PACKED_TEXTURES) {
                cpBridgeMethod = cp.addMethodRef(
                        BRIDGE_CLASS,
                        "tryGetLocalTexturesProperty",
                        "(Ljava/lang/Object;)Ljava/lang/Object;");
                cpPropertyClass = cp.addClass(PROPERTY_CLASS);
                cpObjectClass = cp.addClass("java/lang/Object");
            } else {
                cpBridgeMethod = cp.addMethodRef(
                        BRIDGE_CLASS,
                        "isOurSignedProperty",
                        "(Ljava/lang/Object;)Z");
            }

            // Class header: access_flags(2), this_class(2), super_class(2)
            int classHeaderStart = c.pos;
            c.pos += 6;
            int interfacesCount = c.readU2();
            c.pos += interfacesCount * 2;

            // Fields
            int fieldsCount = c.readU2();
            for (int i = 0; i < fieldsCount; i++) {
                c.pos += 6; // access, name, desc
                skipAttributes(c);
            }
            int methodsStart = c.pos;
            byte[] middleChunk = slice(src, classHeaderStart, methodsStart);

            // Methods
            int methodsCount = c.readU2();
            ByteArrayOutputStream methodsOut = new ByteArrayOutputStream();
            DataOutputStream mdos = new DataOutputStream(methodsOut);
            mdos.writeShort(methodsCount);

            boolean patchedAny = false;
            for (int i = 0; i < methodsCount; i++) {
                int mStart = c.pos;
                int accessFlags = c.readU2();
                int nameIdx = c.readU2();
                int descIdx = c.readU2();
                String mName = cp.getUtf8(nameIdx);
                String mDesc = cp.getUtf8(descIdx);

                int attrsCount = c.readU2();
                boolean isTarget = targetName.equals(mName) && targetDesc.equals(mDesc)
                        && (accessFlags & 0x0400) == 0 && (accessFlags & 0x0100) == 0;

                if (!isTarget) {
                    for (int a = 0; a < attrsCount; a++) {
                        c.pos += 2;
                        int aLen = c.readInt();
                        c.pos += aLen;
                    }
                    mdos.write(src, mStart, c.pos - mStart);
                } else {
                    mdos.writeShort(accessFlags);
                    mdos.writeShort(nameIdx);
                    mdos.writeShort(descIdx);
                    mdos.writeShort(attrsCount);

                    for (int a = 0; a < attrsCount; a++) {
                        int aNameIdx = c.readU2();
                        int aLen = c.readInt();
                        int aDataStart = c.pos;
                        String aName = cp.getUtf8(aNameIdx);
                        if ("Code".equals(aName)) {
                            byte[] newCodeAttr = rewriteCodeAttribute(
                                    src,
                                    aDataStart,
                                    aLen,
                                    cp,
                                    majorVersion,
                                    mode,
                                    cpBridgeMethod,
                                    cpPropertyClass,
                                    cpObjectClass,
                                    cpStackMapTableUtf8);
                            mdos.writeShort(aNameIdx);
                            mdos.writeInt(newCodeAttr.length);
                            mdos.write(newCodeAttr);
                            patchedAny = true;
                        } else {
                            mdos.writeShort(aNameIdx);
                            mdos.writeInt(aLen);
                            mdos.write(src, aDataStart, aLen);
                        }
                        c.pos = aDataStart + aLen;
                    }
                }
            }

            if (!patchedAny) {
                return null;
            }

            // Remaining class attributes
            byte[] tailChunk = slice(src, c.pos, src.length);

            // Reassemble complete classfile
            ByteArrayOutputStream out = new ByteArrayOutputStream(src.length + 256);
            DataOutputStream dos = new DataOutputStream(out);
            dos.writeInt(0xCAFEBABE);
            dos.writeShort(minorVersion);
            dos.writeShort(majorVersion);
            dos.writeShort(cp.size());
            for (int i = 1; i < cp.size(); i++) {
                byte[] entry = cp.entries.get(i);
                if (entry != null) {
                    dos.write(entry);
                }
            }
            dos.write(middleChunk);
            dos.write(methodsOut.toByteArray());
            dos.write(tailChunk);
            dos.flush();
            return out.toByteArray();
        } catch (Throwable t) {
            System.err.println("[CrabLocalSkins] Bytecode patch skipped for " + targetName + ": " + t.getMessage());
            return null;
        }
    }

    private static byte[] rewriteCodeAttribute(
            byte[] src,
            int offset,
            int length,
            CpBuilder cp,
            int majorVersion,
            PatchMode mode,
            int cpBridgeMethod,
            int cpPropertyClass,
            int cpObjectClass,
            int cpStackMapTableUtf8) throws IOException {
        Cursor c = new Cursor(src);
        c.pos = offset;

        int maxStack = c.readU2();
        int maxLocals = c.readU2();
        int origCodeLen = c.readInt();
        int origCodeStart = c.pos;
        c.pos += origCodeLen;

        byte[] preamble;
        int minStack;
        if (mode == PatchMode.GET_PACKED_TEXTURES) {
            // 16 bytes (4-byte aligned):
            // 0..2: nop, nop, nop
            // 3: aload_1
            // 4..6: invokestatic tryGetLocalTexturesProperty
            // 7: dup
            // 8..10: ifnull +7 (target = 15)
            // 11..13: checkcast Property
            // 14: areturn
            // 15: pop
            preamble = new byte[] {
                0x00, 0x00, 0x00,
                0x2B,
                (byte) 0xB8, (byte) (cpBridgeMethod >>> 8), (byte) cpBridgeMethod,
                0x59,
                (byte) 0xC6, 0x00, 0x07,
                (byte) 0xC0, (byte) (cpPropertyClass >>> 8), (byte) cpPropertyClass,
                (byte) 0xB0,
                0x57
            };
            minStack = 2;
        } else {
            // 12 bytes (4-byte aligned):
            // 0..1: nop, nop
            // 2: aload_0
            // 3..5: invokestatic isOurSignedProperty
            // 6..8: ifeq +5 (target = 11)
            // 9: iconst_1
            // 10: ireturn
            // 11: nop
            preamble = new byte[] {
                0x00, 0x00,
                0x2A,
                (byte) 0xB8, (byte) (cpBridgeMethod >>> 8), (byte) cpBridgeMethod,
                (byte) 0x99, 0x00, 0x05,
                0x04,
                (byte) 0xAC,
                0x00
            };
            minStack = 1;
        }

        int shift = preamble.length;
        int newMaxStack = Math.max(maxStack, minStack);

        ByteArrayOutputStream out = new ByteArrayOutputStream(length + 64);
        DataOutputStream dos = new DataOutputStream(out);
        dos.writeShort(newMaxStack);
        dos.writeShort(maxLocals);
        dos.writeInt(shift + origCodeLen);
        dos.write(preamble);
        dos.write(src, origCodeStart, origCodeLen);

        // Exception table: shift start_pc, end_pc, handler_pc
        int exCount = c.readU2();
        dos.writeShort(exCount);
        for (int i = 0; i < exCount; i++) {
            int startPc = c.readU2();
            int endPc = c.readU2();
            int handlerPc = c.readU2();
            int catchType = c.readU2();
            dos.writeShort(startPc + shift);
            dos.writeShort(endPc + shift);
            dos.writeShort(handlerPc + shift);
            dos.writeShort(catchType);
        }

        // Code sub-attributes
        int subAttrsCount = c.readU2();
        boolean hasStackMap = false;
        ByteArrayOutputStream subOut = new ByteArrayOutputStream();
        DataOutputStream sdos = new DataOutputStream(subOut);

        for (int i = 0; i < subAttrsCount; i++) {
            int aNameIdx = c.readU2();
            int aLen = c.readInt();
            int aStart = c.pos;
            String aName = cp.getUtf8(aNameIdx);

            if ("StackMapTable".equals(aName)) {
                hasStackMap = true;
                int origEntries = c.readU2();
                int restLen = aLen - 2;
                byte[] newFrame = buildPrependedFrame(mode, cpObjectClass);
                sdos.writeShort(aNameIdx);
                sdos.writeInt(2 + newFrame.length + restLen);
                sdos.writeShort(origEntries + 1);
                sdos.write(newFrame);
                sdos.write(src, aStart + 2, restLen);
            } else if ("LineNumberTable".equals(aName)) {
                int count = c.readU2();
                sdos.writeShort(aNameIdx);
                sdos.writeInt(aLen);
                sdos.writeShort(count);
                for (int j = 0; j < count; j++) {
                    int startPc = c.readU2();
                    int lineNum = c.readU2();
                    sdos.writeShort(startPc + shift);
                    sdos.writeShort(lineNum);
                }
            } else if ("LocalVariableTable".equals(aName) || "LocalVariableTypeTable".equals(aName)) {
                int count = c.readU2();
                sdos.writeShort(aNameIdx);
                sdos.writeInt(aLen);
                sdos.writeShort(count);
                for (int j = 0; j < count; j++) {
                    int startPc = c.readU2();
                    int lvLen = c.readU2();
                    int nameI = c.readU2();
                    int descI = c.readU2();
                    int slot = c.readU2();
                    sdos.writeShort(startPc + shift);
                    sdos.writeShort(lvLen);
                    sdos.writeShort(nameI);
                    sdos.writeShort(descI);
                    sdos.writeShort(slot);
                }
            } else {
                sdos.writeShort(aNameIdx);
                sdos.writeInt(aLen);
                sdos.write(src, aStart, aLen);
            }
            c.pos = aStart + aLen;
        }

        // Java 6+ (major >= 50) requires a StackMapTable frame at branch targets
        int finalSubAttrsCount = subAttrsCount;
        if (!hasStackMap && majorVersion >= 50) {
            byte[] newFrame = buildPrependedFrame(mode, cpObjectClass);
            sdos.writeShort(cpStackMapTableUtf8);
            sdos.writeInt(2 + newFrame.length);
            sdos.writeShort(1);
            sdos.write(newFrame);
            finalSubAttrsCount++;
        }

        dos.writeShort(finalSubAttrsCount);
        dos.write(subOut.toByteArray());
        dos.flush();
        return out.toByteArray();
    }

    private static byte[] buildPrependedFrame(PatchMode mode, int cpObjectClass) {
        if (mode == PatchMode.GET_PACKED_TEXTURES) {
            // same_locals_1_stack_item_frame at offset 15 (frame_type = 64 + 15 = 79), stack = [Object]
            return new byte[] {
                (byte) (64 + 15),
                0x07, // ITEM_Object
                (byte) (cpObjectClass >>> 8),
                (byte) cpObjectClass
            };
        } else {
            // same_frame at offset 11 (frame_type = 11), empty stack
            return new byte[] { 11 };
        }
    }

    private static void skipAttributes(Cursor c) {
        int count = c.readU2();
        for (int i = 0; i < count; i++) {
            c.pos += 2;
            int len = c.readInt();
            c.pos += len;
        }
    }

    private static byte[] slice(byte[] src, int from, int to) {
        byte[] copy = new byte[to - from];
        System.arraycopy(src, from, copy, 0, copy.length);
        return copy;
    }

    private static final class Cursor {
        final byte[] buf;
        int pos = 0;

        Cursor(byte[] buf) {
            this.buf = buf;
        }

        int readU1() {
            return buf[pos++] & 0xFF;
        }

        int readU2() {
            int b0 = buf[pos++] & 0xFF;
            int b1 = buf[pos++] & 0xFF;
            return (b0 << 8) | b1;
        }

        int readInt() {
            int b0 = buf[pos++] & 0xFF;
            int b1 = buf[pos++] & 0xFF;
            int b2 = buf[pos++] & 0xFF;
            int b3 = buf[pos++] & 0xFF;
            return (b0 << 24) | (b1 << 16) | (b2 << 8) | b3;
        }
    }

    private static final class CpBuilder {
        final List<byte[]> entries;
        final String[] origUtf8s;

        CpBuilder(List<byte[]> entries, String[] origUtf8s) {
            this.entries = entries;
            this.origUtf8s = origUtf8s;
        }

        int size() {
            return entries.size();
        }

        String getUtf8(int index) {
            if (index > 0 && index < origUtf8s.length) {
                return origUtf8s[index];
            }
            return null;
        }

        int findOrAddUtf8(String value) {
            for (int i = 1; i < origUtf8s.length; i++) {
                if (value.equals(origUtf8s[i])) {
                    return i;
                }
            }
            return addUtf8(value);
        }

        int addUtf8(String value) {
            byte[] utf = value.getBytes(StandardCharsets.UTF_8);
            byte[] entry = new byte[3 + utf.length];
            entry[0] = 1;
            entry[1] = (byte) (utf.length >>> 8);
            entry[2] = (byte) utf.length;
            System.arraycopy(utf, 0, entry, 3, utf.length);
            int idx = entries.size();
            entries.add(entry);
            return idx;
        }

        int addClass(String internalName) {
            int nameIdx = findOrAddUtf8(internalName);
            int idx = entries.size();
            entries.add(new byte[] { 7, (byte) (nameIdx >>> 8), (byte) nameIdx });
            return idx;
        }

        int addNameAndType(String name, String desc) {
            int nameIdx = findOrAddUtf8(name);
            int descIdx = findOrAddUtf8(desc);
            int idx = entries.size();
            entries.add(new byte[] {
                12,
                (byte) (nameIdx >>> 8), (byte) nameIdx,
                (byte) (descIdx >>> 8), (byte) descIdx
            });
            return idx;
        }

        int addMethodRef(String owner, String name, String desc) {
            int classIdx = addClass(owner);
            int natIdx = addNameAndType(name, desc);
            int idx = entries.size();
            entries.add(new byte[] {
                10,
                (byte) (classIdx >>> 8), (byte) classIdx,
                (byte) (natIdx >>> 8), (byte) natIdx
            });
            return idx;
        }
    }
}
