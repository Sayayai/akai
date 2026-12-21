package dev.akai.realms.client;

import dev.akai.realms.protocol.RealmCrypto;
import dev.akai.realms.protocol.RealmUri;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.network.chat.CommonComponents;
import net.minecraft.network.chat.Component;

import java.util.function.Consumer;

public final class AddRealmScreen extends Screen {
    private final Screen parent;
    private final Consumer<ServerData> onSave;

    private EditBox nameBox;
    private EditBox uriBox;
    private Component errorText = Component.empty();

    public AddRealmScreen(Screen parent, Consumer<ServerData> onSave) {
        super(Component.translatable("akai_realms.screen.title"));
        this.parent = parent;
        this.onSave = onSave;
    }

    @Override
    protected void init() {
        int centerX = this.width / 2;
        int fieldWidth = Math.min(340, this.width - 40);
        int left = centerX - fieldWidth / 2;
        int y = this.height / 2 - 44;

        this.nameBox = new EditBox(this.font, left, y, fieldWidth, 20, Component.translatable("akai_realms.field.name"));
        this.nameBox.setMaxLength(64);
        this.nameBox.setValue(Component.translatable("akai_realms.field.name_default").getString());
        this.addRenderableWidget(this.nameBox);

        y += 42;
        this.uriBox = new EditBox(this.font, left, y, fieldWidth, 20, Component.translatable("akai_realms.field.uri"));
        this.uriBox.setMaxLength(512);
        this.uriBox.setHint(Component.literal("realm://public@realm.hy2.io/<room>?fp=<64-hex>"));
        this.addRenderableWidget(this.uriBox);

        int btnY = y + 40;
        int btnW = 120;
        this.addRenderableWidget(Button.builder(CommonComponents.GUI_DONE, b -> this.saveAndClose())
                .bounds(centerX - btnW - 6, btnY, btnW, 20)
                .build());
        this.addRenderableWidget(Button.builder(CommonComponents.GUI_CANCEL, b -> this.onClose())
                .bounds(centerX + 6, btnY, btnW, 20)
                .build());

        this.setInitialFocus(this.uriBox);
    }

    private void saveAndClose() {
        String raw = this.uriBox.getValue().trim();
        RealmUri parsed;
        try {
            if (!RealmUri.isRealmAddress(raw)) {
                this.errorText = Component.translatable("akai_realms.error.invalid_uri");
                return;
            }
            parsed = RealmUri.parse(raw);
        } catch (Exception e) {
            this.errorText = Component.translatable("akai_realms.error.invalid_uri");
            return;
        }

        if (parsed.room() == null || parsed.room().trim().length() < 6) {
            this.errorText = Component.translatable("akai_realms.error.invalid_room");
            return;
        }
        if (RealmCrypto.parseFingerprint(parsed.fingerprint()) == null) {
            this.errorText = Component.translatable("akai_realms.error.invalid_fp");
            return;
        }

        String name = this.nameBox.getValue().trim();
        if (name.isEmpty()) {
            name = parsed.room().trim();
        }
        ServerData data = new ServerData(name, parsed.toFullUri(parsed.room(), parsed.fingerprint()), ServerData.Type.OTHER);
        this.onSave.accept(data);
        if (this.minecraft != null) {
            this.minecraft.setScreenAndShow(this.parent);
        }
    }

    @Override
    public void onClose() {
        if (this.minecraft != null) {
            this.minecraft.setScreenAndShow(this.parent);
        }
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor graphics, int mouseX, int mouseY, float partialTick) {
        super.extractRenderState(graphics, mouseX, mouseY, partialTick);
        int centerX = this.width / 2;
        int fieldWidth = Math.min(340, this.width - 40);
        int left = centerX - fieldWidth / 2;
        int y = this.height / 2 - 44;

        graphics.centeredText(this.font, this.title, centerX, y - 34, 0xFFFFFFFF);
        graphics.text(this.font, Component.translatable("akai_realms.field.name"), left, y - 11, 0xFFA0A0A0);
        graphics.text(this.font, Component.translatable("akai_realms.field.uri"), left, y + 31, 0xFFA0A0A0);

        if (!this.errorText.getString().isEmpty()) {
            graphics.centeredText(this.font, this.errorText, centerX, y + 110, 0xFFFF5555);
        }
    }
}
