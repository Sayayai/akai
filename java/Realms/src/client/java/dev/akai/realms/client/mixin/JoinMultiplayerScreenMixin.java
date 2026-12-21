package dev.akai.realms.client.mixin;

import dev.akai.realms.client.AddRealmScreen;
import net.minecraft.client.gui.components.Button;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.multiplayer.JoinMultiplayerScreen;
import net.minecraft.client.gui.screens.multiplayer.ServerSelectionList;
import net.minecraft.client.multiplayer.ServerList;
import net.minecraft.network.chat.Component;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;

@Mixin(JoinMultiplayerScreen.class)
public abstract class JoinMultiplayerScreenMixin extends Screen {
    @Shadow
    private ServerList servers;

    @Shadow
    protected ServerSelectionList serverSelectionList;

    protected JoinMultiplayerScreenMixin(Component title) {
        super(title);
    }

    @Inject(method = "init", at = @At("TAIL"))
    private void akaiRealms$addRealmButton(CallbackInfo ci) {
        int btnWidth = 96;
        int x = this.width - btnWidth - 10;
        int y = 8;
        this.addRenderableWidget(Button.builder(
                        Component.translatable("akai_realms.button.add_realm"),
                        button -> {
                            if (this.minecraft != null) {
                                this.minecraft.setScreenAndShow(new AddRealmScreen(this, data -> {
                                    this.servers.add(data, false);
                                    this.servers.save();
                                    if (this.serverSelectionList != null) {
                                        this.serverSelectionList.updateOnlineServers(this.servers);
                                    }
                                }));
                            }
                        })
                .bounds(x, y, btnWidth, 20)
                .build());
    }
}
