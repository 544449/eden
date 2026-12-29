//! `merchant_greetings` (`TextToSpeechModule.cpp` 1554-1762): what a merchant, trader or
//! crafter says when its window opens, by the map's region and the
//! trader's kind. Source: GWToolbox++ `TextToSpeechModule.cpp`.

use super::TraderType;

/// `(GW::Region, TraderType, greeting)`, in GWToolbox's order.
pub(super) const GREETINGS: [(u32, TraderType, &str); 189] = [
    (
        2,
        TraderType::Merchant,
        "Welcome, traveler, times are hard but I still have goods to trade.",
    ),
    (
        2,
        TraderType::ArmorCrafter,
        "Need armor that can withstand Charr claws?",
    ),
    (
        2,
        TraderType::WeaponCustomizer,
        "Looking for a weapon that can pierce Charr hide?",
    ),
    (
        2,
        TraderType::RuneTrader,
        "Ancient runes, salvaged from the ruins of our kingdom.",
    ),
    (
        2,
        TraderType::MaterialTrader,
        "Materials salvaged from the ruins, at fair prices.",
    ),
    (
        2,
        TraderType::RareMaterialTrader,
        "Rare materials, recovered from the Searing's aftermath.",
    ),
    (
        2,
        TraderType::DyeTrader,
        "Colors to brighten these dark times.",
    ),
    (
        2,
        TraderType::OtherItemCrafter,
        "Need something crafted by skills that survived the Searing?",
    ),
    (
        2,
        TraderType::SkillTrainer,
        "I teach the combat skills needed to survive in these cursed lands.",
    ),
    (
        7,
        TraderType::Merchant,
        "Good day, welcome to beautiful Ascalon!",
    ),
    (
        7,
        TraderType::ArmorCrafter,
        "The finest armor in all of prosperous Ascalon.",
    ),
    (
        7,
        TraderType::WeaponCustomizer,
        "Welcome, these weapons represent centuries of Ascalonian tradition.",
    ),
    (
        7,
        TraderType::RuneTrader,
        "Ancient runes from our kingdom's golden age.",
    ),
    (
        7,
        TraderType::MaterialTrader,
        "The finest materials from across our prosperous kingdom.",
    ),
    (
        7,
        TraderType::RareMaterialTrader,
        "Rare treasures from the abundant lands of Ascalon.",
    ),
    (
        7,
        TraderType::DyeTrader,
        "Vibrant colors from our peaceful realm.",
    ),
    (
        7,
        TraderType::OtherItemCrafter,
        "Greetings, I offer the finest craftsmanship in all of Ascalon.",
    ),
    (
        7,
        TraderType::SkillTrainer,
        "Welcome, I teach the honored traditions of Ascalonian warfare.",
    ),
    (
        0,
        TraderType::Merchant,
        "Good day to you, welcome to my establishment!",
    ),
    (
        0,
        TraderType::ArmorCrafter,
        "Protection fit for nobles and heroes alike.",
    ),
    (
        0,
        TraderType::WeaponCustomizer,
        "Seeking a weapon of distinction?",
    ),
    (
        0,
        TraderType::RuneTrader,
        "Ah, a seeker of magical enhancement with excellent taste.",
    ),
    (
        0,
        TraderType::MaterialTrader,
        "Fine materials from across the kingdom, at your service.",
    ),
    (
        0,
        TraderType::RareMaterialTrader,
        "Rare treasures from the royal vaults of Kryta.",
    ),
    (
        0,
        TraderType::DyeTrader,
        "Royal colors for distinguished customers.",
    ),
    (
        0,
        TraderType::OtherItemCrafter,
        "Greetings, I offer the finest crafting services in Kryta.",
    ),
    (
        0,
        TraderType::SkillTrainer,
        "I shall teach you the refined combat arts of the Krytan nobility.",
    ),
    (
        1,
        TraderType::Merchant,
        "Welcome, brave soul, few venture this deep into the jungle.",
    ),
    (
        1,
        TraderType::ArmorCrafter,
        "Armor tested against the jungle's deadly creatures.",
    ),
    (
        1,
        TraderType::WeaponCustomizer,
        "Weapons tested against the beasts of the deep jungle.",
    ),
    (
        1,
        TraderType::RuneTrader,
        "Ancient magic, whispered by the jungle spirits.",
    ),
    (
        1,
        TraderType::MaterialTrader,
        "Exotic materials from the heart of the Maguuma.",
    ),
    (
        1,
        TraderType::RareMaterialTrader,
        "Rare jungle treasures, if you have the courage.",
    ),
    (
        1,
        TraderType::DyeTrader,
        "Wild colors from nature's most dangerous realm.",
    ),
    (
        1,
        TraderType::OtherItemCrafter,
        "Greetings, I craft with materials blessed by the jungle spirits.",
    ),
    (
        1,
        TraderType::SkillTrainer,
        "The jungle teaches harsh lessons. I can teach you to survive them.",
    ),
    (
        5,
        TraderType::Merchant,
        "Welcome, desert wanderer, supplies are precious here.",
    ),
    (
        5,
        TraderType::ArmorCrafter,
        "Protection forged in the crystal caves.",
    ),
    (
        5,
        TraderType::WeaponCustomizer,
        "Weapons forged in the crystal caves, sharp as dragon glass.",
    ),
    (
        5,
        TraderType::RuneTrader,
        "Ancient power, crystallized in the desert sands.",
    ),
    (
        5,
        TraderType::MaterialTrader,
        "Rare crystals and desert treasures await the worthy.",
    ),
    (
        5,
        TraderType::RareMaterialTrader,
        "Mystical crystals from the heart of the desert.",
    ),
    (
        5,
        TraderType::DyeTrader,
        "Colors as brilliant as crystal formations.",
    ),
    (
        5,
        TraderType::OtherItemCrafter,
        "Greetings, I work with crystal and sand-blessed materials.",
    ),
    (
        5,
        TraderType::SkillTrainer,
        "I teach the ancient arts whispered by the desert winds.",
    ),
    (
        3,
        TraderType::Merchant,
        "Welcome to the peaks, warm yourself and browse my wares.",
    ),
    (
        3,
        TraderType::ArmorCrafter,
        "Dwarven protection, built to last centuries!",
    ),
    (
        3,
        TraderType::WeaponCustomizer,
        "Weapons forged in the ancient dwarven tradition.",
    ),
    (
        3,
        TraderType::RuneTrader,
        "Ancient dwarven runes, carved in stone and memory.",
    ),
    (
        3,
        TraderType::MaterialTrader,
        "Mountain stone and dwarven steel, the finest materials.",
    ),
    (
        3,
        TraderType::RareMaterialTrader,
        "Precious gems from the deepest mountain veins.",
    ),
    (
        3,
        TraderType::DyeTrader,
        "Mountain colors, bold as dwarven courage.",
    ),
    (
        3,
        TraderType::OtherItemCrafter,
        "Greetings, dwarven craftsmanship built to last centuries!",
    ),
    (
        3,
        TraderType::SkillTrainer,
        "I'll teach ye the battle techniques passed down through generations of dwarven warriors!",
    ),
    (
        19,
        TraderType::Merchant,
        "By the forge, another traveler reaches these distant peaks!",
    ),
    (
        19,
        TraderType::ArmorCrafter,
        "Armor tempered by the harshest cold and winds.",
    ),
    (
        19,
        TraderType::WeaponCustomizer,
        "Weapons tempered by the coldest winds and hardest stone.",
    ),
    (
        19,
        TraderType::RuneTrader,
        "Forgotten runes from the edge of the world.",
    ),
    (
        19,
        TraderType::MaterialTrader,
        "Materials from the edge of the world, rare beyond measure.",
    ),
    (
        19,
        TraderType::RareMaterialTrader,
        "Treasures from where the world ends.",
    ),
    (
        19,
        TraderType::DyeTrader,
        "Colors from the world's frozen edge.",
    ),
    (
        19,
        TraderType::OtherItemCrafter,
        "Welcome, hardy soul, few seek crafting in these remote lands.",
    ),
    (
        19,
        TraderType::SkillTrainer,
        "At the world's edge, only the strongest techniques survive. Let me teach them to you.",
    ),
    (
        11,
        TraderType::Merchant,
        "Honorable student, welcome to this place of learning.",
    ),
    (
        11,
        TraderType::ArmorCrafter,
        "Protection crafted with the wisdom of ancient masters.",
    ),
    (
        11,
        TraderType::WeaponCustomizer,
        "Weapons forged in the sacred traditions of Shing Jea.",
    ),
    (
        11,
        TraderType::RuneTrader,
        "Ancient symbols blessed by monastery wisdom.",
    ),
    (
        11,
        TraderType::MaterialTrader,
        "Materials blessed by the monastery's ancient wisdom.",
    ),
    (
        11,
        TraderType::RareMaterialTrader,
        "Rare treasures from the sacred archives.",
    ),
    (
        11,
        TraderType::DyeTrader,
        "Colors harmonious as monastery gardens.",
    ),
    (
        11,
        TraderType::OtherItemCrafter,
        "Greetings, I craft with the wisdom of ancient masters.",
    ),
    (
        11,
        TraderType::SkillTrainer,
        "Welcome, young student - I shall guide you in the ancient martial ways of Shing Jea.",
    ),
    (
        8,
        TraderType::Merchant,
        "Welcome to Kaineng City, the finest goods from across the empire!",
    ),
    (
        8,
        TraderType::ArmorCrafter,
        "City armor, where tradition meets innovation.",
    ),
    (
        8,
        TraderType::WeaponCustomizer,
        "Weapons crafted in the heart of the empire's greatest city.",
    ),
    (
        8,
        TraderType::RuneTrader,
        "Imperial runes from the empire's vast collection.",
    ),
    (
        8,
        TraderType::MaterialTrader,
        "Urban treasures and exotic materials from every corner of Cantha.",
    ),
    (
        8,
        TraderType::RareMaterialTrader,
        "Rare goods from the empire's endless markets.",
    ),
    (
        8,
        TraderType::DyeTrader,
        "Imperial colors from the city of endless hues.",
    ),
    (
        8,
        TraderType::OtherItemCrafter,
        "Greetings, city craftsmanship meets ancient tradition.",
    ),
    (
        8,
        TraderType::SkillTrainer,
        "In the empire's greatest city, I teach the most refined combat techniques.",
    ),
    (
        9,
        TraderType::Merchant,
        "Welcome to our sacred forests, nature's bounty awaits.",
    ),
    (
        9,
        TraderType::ArmorCrafter,
        "Protection blessed by the forest spirits.",
    ),
    (
        9,
        TraderType::WeaponCustomizer,
        "Weapons blessed by the ancient spirits of the wood.",
    ),
    (
        9,
        TraderType::RuneTrader,
        "Forest runes, whispered by ancient trees.",
    ),
    (
        9,
        TraderType::MaterialTrader,
        "Materials harvested with respect for the eternal forest.",
    ),
    (
        9,
        TraderType::RareMaterialTrader,
        "Sacred forest treasures, given freely by nature.",
    ),
    (
        9,
        TraderType::DyeTrader,
        "Forest colors, as eternal as the trees.",
    ),
    (
        9,
        TraderType::OtherItemCrafter,
        "Greetings, friend of the forest, I craft with nature's blessing.",
    ),
    (
        9,
        TraderType::SkillTrainer,
        "The eternal forest whispers its secrets. I can teach you its ancient fighting ways.",
    ),
    (
        10,
        TraderType::Merchant,
        "Welcome, sea-friend, the jade winds bring good fortune.",
    ),
    (
        10,
        TraderType::ArmorCrafter,
        "Protection blessed by the jade sea's power.",
    ),
    (
        10,
        TraderType::WeaponCustomizer,
        "Weapons forged with the strength of the eternal tides.",
    ),
    (
        10,
        TraderType::RuneTrader,
        "Sea runes, carved by tidal forces.",
    ),
    (
        10,
        TraderType::MaterialTrader,
        "Treasures from the jade sea, brought by favorable winds.",
    ),
    (
        10,
        TraderType::RareMaterialTrader,
        "Rare jade gifts from the eternal sea.",
    ),
    (
        10,
        TraderType::DyeTrader,
        "Sea colors, shifting like jade waters.",
    ),
    (
        10,
        TraderType::OtherItemCrafter,
        "Greetings, I craft with materials blessed by the jade sea.",
    ),
    (
        10,
        TraderType::SkillTrainer,
        "Like the shifting tides, I teach the fluid combat arts of the Luxon armadas.",
    ),
    (
        15,
        TraderType::Merchant,
        "Ahlan wa sahlan, welcome to the jewel of Elona!",
    ),
    (
        15,
        TraderType::ArmorCrafter,
        "Island protection, light as sea breeze.",
    ),
    (
        15,
        TraderType::WeaponCustomizer,
        "Weapons blessed by the island winds and morning sun.",
    ),
    (
        15,
        TraderType::RuneTrader,
        "Island runes, blessed by ocean spirits.",
    ),
    (
        15,
        TraderType::MaterialTrader,
        "Exotic materials from the trade winds of Istan.",
    ),
    (
        15,
        TraderType::RareMaterialTrader,
        "Precious island treasures from hidden coves.",
    ),
    (
        15,
        TraderType::DyeTrader,
        "Tropical colors, bright as paradise.",
    ),
    (
        15,
        TraderType::OtherItemCrafter,
        "Greetings, honored traveler, island craftsmanship at its finest.",
    ),
    (
        15,
        TraderType::SkillTrainer,
        "Welcome, traveler! I teach the graceful combat arts perfected under Elonian sun.",
    ),
    (
        12,
        TraderType::Merchant,
        "Welcome, desert warrior, Kourna's goods serve the strong.",
    ),
    (
        12,
        TraderType::ArmorCrafter,
        "Armor tested against centaurs and corsairs.",
    ),
    (
        12,
        TraderType::WeaponCustomizer,
        "Weapons tested against the centaurs and corsairs.",
    ),
    (
        12,
        TraderType::RuneTrader,
        "Battle runes, forged in conflict.",
    ),
    (
        12,
        TraderType::MaterialTrader,
        "Materials hardened by sun and survival, proven in battle.",
    ),
    (
        12,
        TraderType::RareMaterialTrader,
        "War spoils from the harsh mainland.",
    ),
    (
        12,
        TraderType::DyeTrader,
        "Desert colors, bold as warrior courage.",
    ),
    (
        12,
        TraderType::OtherItemCrafter,
        "Greetings, I forge in the harsh fires of the mainland.",
    ),
    (
        12,
        TraderType::SkillTrainer,
        "In Kourna, only the strong survive. I teach the brutal arts of desert warfare.",
    ),
    (
        13,
        TraderType::Merchant,
        "Welcome to Vabbi, land of princes and prosperity!",
    ),
    (
        13,
        TraderType::ArmorCrafter,
        "Armor fit for princes, adorned with precious gems.",
    ),
    (
        13,
        TraderType::WeaponCustomizer,
        "Weapons fit for princes, adorned with precious gems.",
    ),
    (
        13,
        TraderType::RuneTrader,
        "Royal runes from the prince's collections.",
    ),
    (
        13,
        TraderType::MaterialTrader,
        "The finest materials gold can buy, from Vabbi's treasuries.",
    ),
    (
        13,
        TraderType::RareMaterialTrader,
        "Princely treasures from royal vaults.",
    ),
    (
        13,
        TraderType::DyeTrader,
        "Royal colors, luxurious as palace silks.",
    ),
    (
        13,
        TraderType::OtherItemCrafter,
        "Greetings, only the most exquisite craftsmanship in Vabbi.",
    ),
    (
        13,
        TraderType::SkillTrainer,
        "I teach the elegant combat arts favored by Vabbi's noble princes.",
    ),
    (
        14,
        TraderType::Merchant,
        "Welcome, brave soul, few dare trade in these cursed lands.",
    ),
    (
        14,
        TraderType::ArmorCrafter,
        "Protection against demons and cursed winds.",
    ),
    (
        14,
        TraderType::WeaponCustomizer,
        "Weapons forged to face demons and the undead hordes.",
    ),
    (
        14,
        TraderType::RuneTrader,
        "Cursed runes, powerful but dangerous.",
    ),
    (
        14,
        TraderType::MaterialTrader,
        "Materials touched by darkness, powerful but dangerous.",
    ),
    (
        14,
        TraderType::RareMaterialTrader,
        "Forbidden treasures from the cursed realm.",
    ),
    (
        14,
        TraderType::DyeTrader,
        "Dark colors from the realm of shadows.",
    ),
    (
        14,
        TraderType::OtherItemCrafter,
        "Greetings, I work despite the sulfurous winds and darkness.",
    ),
    (
        14,
        TraderType::SkillTrainer,
        "In this cursed realm, I teach the forbidden arts needed to fight demons.",
    ),
    (
        20,
        TraderType::Merchant,
        "You dare trade in Charr lands, your courage impresses me.",
    ),
    (
        20,
        TraderType::ArmorCrafter,
        "Armor stolen from Charr forges.",
    ),
    (
        20,
        TraderType::WeaponCustomizer,
        "Weapons forged in the furnaces of our enemies.",
    ),
    (
        20,
        TraderType::RuneTrader,
        "Charr runes, taken from their shamans.",
    ),
    (
        20,
        TraderType::MaterialTrader,
        "Materials stolen from the very heart of Charr power.",
    ),
    (
        20,
        TraderType::RareMaterialTrader,
        "War trophies from the enemy homeland.",
    ),
    (
        20,
        TraderType::DyeTrader,
        "Colors of war from enemy territory.",
    ),
    (
        20,
        TraderType::OtherItemCrafter,
        "By the flame, a human seeks crafting in Charr territory!",
    ),
    (
        20,
        TraderType::SkillTrainer,
        "Incredible! A human seeks training in the heart of Charr territory. I admire your boldness.",
    ),
    (
        6,
        TraderType::Merchant,
        "Welcome, eternal warrior, even here commerce finds a way.",
    ),
    (
        6,
        TraderType::ArmorCrafter,
        "Protection forged in eternal fires.",
    ),
    (
        6,
        TraderType::WeaponCustomizer,
        "Weapons forged in the fires of the eternal realm.",
    ),
    (
        6,
        TraderType::RuneTrader,
        "Eternal runes from beyond mortal understanding.",
    ),
    (
        6,
        TraderType::MaterialTrader,
        "Materials from beyond the mortal realm, precious beyond gold.",
    ),
    (
        6,
        TraderType::RareMaterialTrader,
        "Treasures from the realm of eternal flame.",
    ),
    (6, TraderType::DyeTrader, "Colors from the eternal realm."),
    (
        6,
        TraderType::OtherItemCrafter,
        "Greetings, I craft with materials touched by eternity.",
    ),
    (
        6,
        TraderType::SkillTrainer,
        "In the realm of eternal flame, I teach techniques that transcend mortal understanding.",
    ),
    (
        16,
        TraderType::Merchant,
        "Welcome to this realm of shadows, trade persists even here.",
    ),
    (
        16,
        TraderType::ArmorCrafter,
        "Protection forged in anguish and shadow.",
    ),
    (
        16,
        TraderType::WeaponCustomizer,
        "Weapons forged in anguish, tempered by eternal suffering.",
    ),
    (
        16,
        TraderType::RuneTrader,
        "Runes of torment from the shadow realm.",
    ),
    (
        16,
        TraderType::MaterialTrader,
        "Materials born of anguish, powerful beyond mortal understanding.",
    ),
    (
        16,
        TraderType::RareMaterialTrader,
        "Treasures from the realm of eternal torment.",
    ),
    (
        16,
        TraderType::DyeTrader,
        "Shadow colors from the realm of anguish.",
    ),
    (
        16,
        TraderType::OtherItemCrafter,
        "Greetings, shadow-walker, I craft with the essence of torment.",
    ),
    (
        16,
        TraderType::SkillTrainer,
        "In this realm of endless torment, I teach the dark arts born of eternal suffering.",
    ),
    (
        17,
        TraderType::Merchant,
        "Welcome, scholar, the Asura have many wondrous inventions to trade.",
    ),
    (
        17,
        TraderType::ArmorCrafter,
        "Asura technology meets traditional protection.",
    ),
    (
        17,
        TraderType::WeaponCustomizer,
        "Weapons enhanced with Asura ingenuity and magical innovation.",
    ),
    (
        17,
        TraderType::RuneTrader,
        "Runic magic refined by Asura intellectual prowess.",
    ),
    (
        17,
        TraderType::MaterialTrader,
        "Advanced materials and technological components from Asura laboratories.",
    ),
    (
        17,
        TraderType::RareMaterialTrader,
        "Rare components from the most advanced Asura research facilities.",
    ),
    (
        17,
        TraderType::DyeTrader,
        "Pigments created through superior Asura alchemical processes.",
    ),
    (
        17,
        TraderType::OtherItemCrafter,
        "Greetings, I craft using the most advanced Asura methodologies.",
    ),
    (
        17,
        TraderType::SkillTrainer,
        "I teach combat techniques enhanced by superior Asura intellectual analysis.",
    ),
    (
        18,
        TraderType::Merchant,
        "Welcome to the depths, few surface dwellers venture this far below.",
    ),
    (
        18,
        TraderType::ArmorCrafter,
        "Protection forged in the deepest caverns and underground forges.",
    ),
    (
        18,
        TraderType::WeaponCustomizer,
        "Weapons crafted from the treasures hidden in Tyria's depths.",
    ),
    (
        18,
        TraderType::RuneTrader,
        "Ancient runes discovered in the deepest underground chambers.",
    ),
    (
        18,
        TraderType::MaterialTrader,
        "Materials mined from the deepest veins beneath the world.",
    ),
    (
        18,
        TraderType::RareMaterialTrader,
        "Precious stones and metals from the world's hidden depths.",
    ),
    (
        18,
        TraderType::DyeTrader,
        "Deep earth colors from the underground realm.",
    ),
    (
        18,
        TraderType::OtherItemCrafter,
        "Greetings, I work with materials from the deepest places of the world.",
    ),
    (
        18,
        TraderType::SkillTrainer,
        "In the depths where few dare tread, I teach the underground fighting arts.",
    ),
    (
        21,
        TraderType::Merchant,
        "Welcome to Embark Beach! Goods from across the world.",
    ),
    (
        21,
        TraderType::ArmorCrafter,
        "Armor from every tradition, all in one place.",
    ),
    (
        21,
        TraderType::WeaponCustomizer,
        "Weapons from every corner of the world.",
    ),
    (
        21,
        TraderType::RuneTrader,
        "Runes from across the known world.",
    ),
    (
        21,
        TraderType::MaterialTrader,
        "Materials from every land, what do you need?",
    ),
    (
        21,
        TraderType::RareMaterialTrader,
        "Rare treasures from distant shores.",
    ),
    (
        21,
        TraderType::DyeTrader,
        "Colors from every culture and tradition.",
    ),
    (
        21,
        TraderType::OtherItemCrafter,
        "Greetings, I use techniques from across the world.",
    ),
    (
        21,
        TraderType::SkillTrainer,
        "Welcome! I teach arts from every tradition.",
    ),
];
