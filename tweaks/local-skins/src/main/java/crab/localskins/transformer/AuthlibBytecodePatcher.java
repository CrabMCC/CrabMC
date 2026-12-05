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
    private static final String HOOK_PROP_PACKED = "crab.localskins.hook.packed";
    private static final String HOOK_PROP_MAP = "crab.localskins.hook.map";
    private static final String HOOK_PROP_SIG = "crab.localskins.hook.sig";
    private static final String HTTP_BRIDGE_CLASS = "crab/localskins/transformer/LocalHttpBridge";
    private static final String PROPERTY_CLASS = "com/mojang/authlib/properties/Property";
    private static final String MAP_CLASS = "java/util/Map";
    private static final String URL_CONNECTION_CLASS = "java/net/URLConnection";

    private AuthlibBytecodePatcher() {}

    public static byte[] patchSessionService(byte[] classBytes) {
        byte[] modern = patchMethod(
                classBytes,
                "getPackedTextures",
                "(Lcom/mojang/authlib/GameProfile;)Lcom/mojang/authlib/properties/Property;",
                PatchMode.GET_PACKED_TEXTURES);
        if (modern != null) {
            return modern;
        }
        return patchMethod(
                classBytes,
                "getTextures",
                "(Lcom/mojang/authlib/GameProfile;Z)Ljava/util/Map;",
                PatchMode.GET_TEXTURES_MAP);
    }

    public static byte[] patchProperty(byte[] classBytes) {
        return patchMethod(
                classBytes,
                "isSignatureValid",
                "(Ljava/security/PublicKey;)Z",
                PatchMode.IS_SIGNATURE_VALID);
    }

    /**
     * Patches `sun.net.www.protocol.http.Handler` and `sun.net.www.protocol.https.Handler`
     * (`openConnection(URL)` and `openConnection(URL, Proxy)`) without claiming the global
     * `URL.setURLStreamHandlerFactory` slot.
     */
    public static byte[] patchUrlProtocolHandler(byte[] classBytes) {
        byte[] step1 = patchMethod(
                classBytes,
                "openConnection",
                "(Ljava/net/URL;Ljava/net/Proxy;)Ljava/net/URLConnection;",
                PatchMode.HTTP_OPEN_CONNECTION,
                true);
        byte[] base = step1 != null ? step1 : classBytes;
        byte[] step2 = patchMethod(
                base,
                "openConnection",
                "(Ljava/net/URL;)Ljava/net/URLConnection;",
                PatchMode.HTTP_OPEN_CONNECTION,
                step1 == null);
        if (step2 != null) {
            return step2;
        }
        return step1;
    }

    private enum PatchMode {
        GET_PACKED_TEXTURES,
        GET_TEXTURES_MAP,
        IS_SIGNATURE_VALID,
        HTTP_OPEN_CONNECTION
    }

    private static byte[] patchMethod(
            byte[] src, String targetName, String targetDesc, PatchMode mode) {
        return patchMethod(src, targetName, targetDesc, mode, true);
    }

    private static byte[] patchMethod(
            byte[] src,
            String targetName,
            String targetDesc,
            PatchMode mode,
            boolean rejectIfBridgePresent) {
        try {
            Cursor c = new Cursor(src);
            int magic = c.readInt();
            if (magic != 0xCAFEBABE) {
                return null;
            }
            int minorVersion = c.readU2();
            int majorVersion = c.readU2();

            int origCpCount = c.readU2();
            if (origCpCount <= 1 || origCpCount + 48 >= 65535) {
                return null;
            }
            List<byte[]> cpEntries = new ArrayList<byte[]>(origCpCount + 48);
            String[] utf8s = new String[origCpCount];
            cpEntries.add(null); // index 0 unused

            for (int i = 1; i < origCpCount; i++) {
                int start = c.pos;
                int tag = c.readU1();
                switch (tag) {
                    case 1: { // Utf8
                        int len = c.readU2();
                        String s = new String(src, c.pos, len, StandardCharsets.UTF_8);
                        if (rejectIfBridgePresent
                                && (HOOK_PROP_PACKED.equals(s)
                                        || HOOK_PROP_MAP.equals(s)
                                        || HOOK_PROP_SIG.equals(s)
                                        || (mode == PatchMode.HTTP_OPEN_CONNECTION
                                                && HTTP_BRIDGE_CLASS.equals(s)))) {
                            // Already instrumented; avoid double-patching on retransform.
                            return null;
                        }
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
            int cpBridgeMethod = -1;
            int cpSystemGetProps = -1;
            int cpHookKeyString = -1;
            int cpHashtableGet = -1;
            int cpFunctionClass = -1;
            int cpFunctionApply = -1;
            int cpPropertyClass = -1;
            int cpObjectClass = -1;
            int cpStackMapTableUtf8 = cp.findOrAddUtf8("StackMapTable");

            if (mode == PatchMode.HTTP_OPEN_CONNECTION) {
                cpBridgeMethod = cp.addMethodRef(
                        HTTP_BRIDGE_CLASS,
                        "tryOpenLocalConnection",
                        "(Ljava/net/URL;)Ljava/net/URLConnection;");
                cpObjectClass = cp.addClass(URL_CONNECTION_CLASS);
            } else {
                // Pure java.base dispatch (System.getProperties().get(key) -> Function.apply(arg))
                // so Authlib classes never link against crab.* under Fabric KnotClassLoader or JPMS.
                cpSystemGetProps = cp.addMethodRef(
                        "java/lang/System",
                        "getProperties",
                        "()Ljava/util/Properties;");
                String hookKey = mode == PatchMode.GET_PACKED_TEXTURES
                        ? HOOK_PROP_PACKED
                        : (mode == PatchMode.GET_TEXTURES_MAP ? HOOK_PROP_MAP : HOOK_PROP_SIG);
                cpHookKeyString = cp.addString(hookKey);
                cpHashtableGet = cp.addMethodRef(
                        "java/util/Hashtable",
                        "get",
                        "(Ljava/lang/Object;)Ljava/lang/Object;");
                cpFunctionClass = cp.addClass("java/util/function/Function");
                cpFunctionApply = cp.addInterfaceMethodRef(
                        "java/util/function/Function",
                        "apply",
                        "(Ljava/lang/Object;)Ljava/lang/Object;");
                cpObjectClass = cp.addClass("java/lang/Object");
                if (mode == PatchMode.GET_PACKED_TEXTURES) {
                    cpPropertyClass = cp.addClass(PROPERTY_CLASS);
                } else if (mode == PatchMode.GET_TEXTURES_MAP) {
                    cpPropertyClass = cp.addClass(MAP_CLASS);
                }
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
                                    cpSystemGetProps,
                                    cpHookKeyString,
                                    cpHashtableGet,
                                    cpFunctionClass,
                                    cpFunctionApply,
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
            int cpSystemGetProps,
            int cpHookKeyString,
            int cpHashtableGet,
            int cpFunctionClass,
            int cpFunctionApply,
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
        if (mode == PatchMode.GET_PACKED_TEXTURES || mode == PatchMode.GET_TEXTURES_MAP) {
            // 32 bytes (4-byte aligned), pure java.base calls:
            // 0:      nop
            // 1..3:   invokestatic System.getProperties()
            // 4..6:   ldc_w hookKeyString
            // 7..9:   invokevirtual Hashtable.get(Object)Object
            // 10:     dup
            // 11..13: ifnull +20 (target = 31)
            // 14..16: checkcast java/util/function/Function
            // 17:     aload_1 (GameProfile)
            // 18..22: invokeinterface Function.apply(Object)Object (count=2, 0)
            // 23:     dup
            // 24..26: ifnull +7 (target = 31)
            // 27..29: checkcast Property / Map
            // 30:     areturn
            // 31:     pop  (single branch target = shift - 1, stack = [Object])
            preamble = new byte[] {
                0x00,
                (byte) 0xB8, (byte) (cpSystemGetProps >>> 8), (byte) cpSystemGetProps,
                0x13, (byte) (cpHookKeyString >>> 8), (byte) cpHookKeyString,
                (byte) 0xB6, (byte) (cpHashtableGet >>> 8), (byte) cpHashtableGet,
                0x59,
                (byte) 0xC6, 0x00, 0x14,
                (byte) 0xC0, (byte) (cpFunctionClass >>> 8), (byte) cpFunctionClass,
                0x2B,
                (byte) 0xB9, (byte) (cpFunctionApply >>> 8), (byte) cpFunctionApply, 0x02, 0x00,
                0x59,
                (byte) 0xC6, 0x00, 0x07,
                (byte) 0xC0, (byte) (cpPropertyClass >>> 8), (byte) cpPropertyClass,
                (byte) 0xB0,
                0x57
            };
            minStack = 2;
        } else if (mode == PatchMode.HTTP_OPEN_CONNECTION) {
            // 16 bytes (4-byte aligned):
            // 0..2: nop, nop, nop
            // 3: aload_1 (URL)
            // 4..6: invokestatic tryOpenLocalConnection(URL) -> URLConnection
            // 7: dup
            // 8..10: ifnull +7 (target = 15)
            // 11..13: nop, nop, nop
            // 14: areturn
            // 15: pop
            preamble = new byte[] {
                0x00, 0x00, 0x00,
                0x2B,
                (byte) 0xB8, (byte) (cpBridgeMethod >>> 8), (byte) cpBridgeMethod,
                0x59,
                (byte) 0xC6, 0x00, 0x07,
                0x00, 0x00, 0x00,
                (byte) 0xB0,
                0x57
            };
            minStack = 2;
        } else {
            // 32 bytes (4-byte aligned), pure java.base calls for Property.isSignatureValid(PublicKey):
            // 0:      nop
            // 1..3:   invokestatic System.getProperties()
            // 4..6:   ldc_w HOOK_PROP_SIG
            // 7..9:   invokevirtual Hashtable.get(Object)Object
            // 10:     dup
            // 11..13: ifnull +20 (target = 31)
            // 14..16: checkcast java/util/function/Function
            // 17:     aload_0 (this Property)
            // 18..22: invokeinterface Function.apply(Object)Object (count=2, 0)
            // 23:     dup
            // 24..26: ifnull +7 (target = 31)
            // 27:     pop
            // 28:     nop
            // 29:     iconst_1
            // 30:     ireturn
            // 31:     pop  (single branch target = shift - 1, stack = [Object])
            preamble = new byte[] {
                0x00,
                (byte) 0xB8, (byte) (cpSystemGetProps >>> 8), (byte) cpSystemGetProps,
                0x13, (byte) (cpHookKeyString >>> 8), (byte) cpHookKeyString,
                (byte) 0xB6, (byte) (cpHashtableGet >>> 8), (byte) cpHashtableGet,
                0x59,
                (byte) 0xC6, 0x00, 0x14,
                (byte) 0xC0, (byte) (cpFunctionClass >>> 8), (byte) cpFunctionClass,
                0x2A,
                (byte) 0xB9, (byte) (cpFunctionApply >>> 8), (byte) cpFunctionApply, 0x02, 0x00,
                0x59,
                (byte) 0xC6, 0x00, 0x07,
                0x57,
                0x00,
                0x04,
                (byte) 0xAC,
                0x57
            };
            minStack = 2;
        }

        int shift = preamble.length;
        if (origCodeLen + shift >= 65535) {
            throw new IOException("Method bytecode too large to patch safely");
        }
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
        if (mode == PatchMode.HTTP_OPEN_CONNECTION) {
            // same_locals_1_stack_item_frame at offset 15 (frame_type = 64 + 15 = 79)
            return new byte[] {
                (byte) (64 + 15),
                0x07, // ITEM_Object
                (byte) (cpObjectClass >>> 8),
                (byte) cpObjectClass
            };
        } else {
            // same_locals_1_stack_item_frame at offset 31 (frame_type = 64 + 31 = 95)
            return new byte[] {
                (byte) (64 + 31),
                0x07, // ITEM_Object
                (byte) (cpObjectClass >>> 8),
                (byte) cpObjectClass
            };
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

        int addString(String value) {
            int utfIdx = findOrAddUtf8(value);
            int idx = entries.size();
            entries.add(new byte[] { 8, (byte) (utfIdx >>> 8), (byte) utfIdx });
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

        int addInterfaceMethodRef(String owner, String name, String desc) {
            int classIdx = addClass(owner);
            int natIdx = addNameAndType(name, desc);
            int idx = entries.size();
            entries.add(new byte[] {
                11,
                (byte) (classIdx >>> 8), (byte) classIdx,
                (byte) (natIdx >>> 8), (byte) natIdx
            });
            return idx;
        }
    }
}
