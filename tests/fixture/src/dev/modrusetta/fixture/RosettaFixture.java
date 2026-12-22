package dev.modrusetta.fixture;

import net.fabricmc.api.ModInitializer;
import net.minecraft.core.Registry;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.world.item.Item;
import net.minecraft.world.level.block.Block;

public class RosettaFixture implements ModInitializer {
    public static final Block ROSETTA_STONE = new Block(Block.Properties.of().strength(3.0F));
    public static final Item CHISEL = new Item(new Item.Properties());

    @Override
    public void onInitialize() {
        Registry.register(BuiltInRegistries.BLOCK, "rosetta_fixture:rosetta_stone", ROSETTA_STONE);
        Registry.register(BuiltInRegistries.ITEM, "rosetta_fixture:chisel", CHISEL);
    }
}
