package dev.akai.realms.client;

import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.network.chat.CommonComponents;
import net.minecraft.network.chat.Component;

import java.util.concurrent.atomic.AtomicBoolean;

public final class ConnectingRealmScreen extends Screen {
    private final Screen parent;
    private final AtomicBoolean cancelled;
    private volatile Component statusText;

    public ConnectingRealmScreen(Screen parent, AtomicBoolean cancelled, Component initialStatus) {
        super(Component.translatable("akai_realms.screen.title"));
        this.parent = parent;
        this.cancelled = cancelled;
        this.statusText = initialStatus;
    }

    public void updateStatus(Component status) {
        this.statusText = status;
    }

    @Override
    protected void init() {
        int btnW = 200;
        this.addRenderableWidget(Button.builder(CommonComponents.GUI_CANCEL, b -> this.onClose())
                .bounds(this.width / 2 - btnW / 2, this.height / 2 + 24, btnW, 20)
                .build());
    }

    @Override
    public boolean shouldCloseOnEsc() {
        return true;
    }

    @Override
    public void onClose() {
        this.cancelled.set(true);
        AkaiRealmsClient.closeActiveTunnel();
        if (this.minecraft != null) {
            this.minecraft.setScreenAndShow(this.parent);
        }
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor graphics, int mouseX, int mouseY, float partialTick) {
        super.extractRenderState(graphics, mouseX, mouseY, partialTick);
        graphics.centeredText(this.font, this.statusText, this.width / 2, this.height / 2 - 12, 0xFFFFFFFF);
    }
}
